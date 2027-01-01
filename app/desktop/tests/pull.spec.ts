import { createHash } from 'node:crypto';
import { chromium, expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { beside, cause, day, every, morning, name, now, portal, rule, search, type Ask } from './beside';
import { changed, checks, many, opens, pulls } from './pull';
import { large, pocket } from './phone';
import { faint, find, focusMark, headline, inSight, poll, request, seedMessages, shapes, tinted, unmarked, visit } from './rig';

test.use({ timezoneId: 'Europe/Paris' });
test.beforeEach(({ page }, info) => {
  if (!info.tags.includes('@diff-layout')) return page.clock.install({ time: now });
});

const sizes = { one: { width: 390, height: 844 }, two: { width: 1512, height: 944 }, three: { width: 2560, height: 1440 } };

/** Iris is the subject at rest: her PR shows with nothing opened, except on one page. */
async function start(page: Page, size: keyof typeof sizes = 'two', pull = pulls(), asks: Ask[] = []) {
  await page.setViewportSize(sizes[size]);
  return { ...(await day(page, { ...pull, asks })), pull };
}

const section = (page: Page) => beside(page).locator('[data-part=agent-pull]');
const title = (page: Page) => section(page).getByRole('heading', { level: 3 });
const fileList = (page: Page) => section(page).getByRole('list', { name: 'Fichiers changés' });
const folder = (page: Page, name = '') => fileList(page).locator(`[data-row$="${name}/"]`);
/** The files. Over twelve of them, each is under the row of its folder. */
const rows = (page: Page) => fileList(page).locator('[data-row]:not([data-row$="/"])');
const code = (page: Page, path: string) => section(page).getByRole('group', { name: 'Changements de ' + path });
const unfolded = (page: Page) =>
  section(page).locator('details').evaluateAll((all) => all.flatMap((el, i) => ((el as HTMLDetailsElement).open ? [i] : [])));
const more = (page: Page) => section(page).getByRole('button', { name: /^(Fichiers suivants|Lecture…)$/ });
const unfoldAll = (page: Page) =>
  rows(page).locator('details:not([open]) > summary').evaluateAll((all) => all.forEach((row) => (row as HTMLElement).click()));
/** A key acts on what shows, and an engine can bring a control into view after it gave it the focus. */
async function enter(control: Locator) {
  await control.focus();
  await expect(control).toBeInViewport({ ratio: 1 });
  await control.press('Enter');
}
/** So many files are there, and the changes of each one hold these words. */
async function hold(page: Page, words: string, files: number) {
  await expect(rows(page)).toHaveCount(files);
  await unfoldAll(page);
  await expect(rows(page).filter({ hasText: 'more ' + words })).toHaveCount(files);
}
/** What is left to read. */
const count = (page: Page) => section(page).locator('[aria-live=polite]');
/** The files that are read. */
const readOnes = (page: Page) => rows(page).locator('summary').filter({ hasText: /lu$/ });
const github = (page: Page) => section(page).getByRole('link', { name: 'Ouvrir la PR 241 sur GitHub' });

/** A digit answers the question and goes to this answer. Where the focus is lost, it opens a space instead. */
async function digit(page: Page, n: 1 | 2) {
  const chosen = request(page).getByRole('radio').nth(n - 1);
  await page.keyboard.press(String(n));
  await expect(chosen).toBeChecked();
  await expect(chosen).toBeFocused();
  await expect(page.locator('nav [aria-current]')).toHaveAccessibleName(/^Fleet/);
  return chosen;
}
/** What scrolls the words of the page. */
const words = (page: Page) => beside(page).getByRole('region', { name: 'Conversation de l’agent' });
/** A click on plain text takes the focus from what had it. What scrolls has it from then on, before anything leaves. */
async function away(page: Page) {
  await title(page).click();
  await expect(words(page)).toBeFocused();
}

/** A reading that takes its time, until it is let go. */
function held(part = '') {
  let go!: () => void;
  const wait = new Promise<void>((done) => (go = done));
  return { answer: (asked: string) => (asked.startsWith(part) ? wait : undefined), go };
}

/** What AC-1 counts: the words of each column without the lines of code, and what can be pressed. */
async function calm(page: Page, clicks: number, most = 125) {
  await page.addStyleTag({ content: 'pre { visibility: hidden }' });
  const seen = await inSight(page);
  expect(seen.clicks).toContain('Ouvrir la PR 241 sur GitHub');
  expect(seen.clicks.length, seen.clicks.join(' | ')).toBeLessThanOrEqual(clicks);
  for (const words of seen.columns) expect(words.split(' ').length, words).toBeLessThanOrEqual(most);
  return seen;
}

/** The pages that the app asked the system to open. */
async function links(page: Page, fails = false) {
  await page.evaluate((fails) => {
    const host = window as unknown as {
      opened: string[];
      __TAURI_INTERNALS__: { invoke(name: string, args: { url: string }): Promise<unknown> };
    };
    const { invoke } = host.__TAURI_INTERNALS__;
    host.opened = [];
    host.__TAURI_INTERNALS__.invoke = async (name, args) => {
      if (name !== 'open_web_link') return invoke(name, args);
      host.opened.push(args.url);
      if (fails) throw new Error('no browser');
    };
  }, fails);
  return () => page.evaluate(() => (window as unknown as { opened: string[] }).opened);
}

for (const [size, open] of [['two', [0]], ['three', [0, 1, 2]]] as const)
  test(`The PR of the one that asks shows under its words at ${sizes[size].width} px, with nothing opened`, { tag: '@flow' }, async ({ page }) => {
    const pull = pulls();
    pull.first.files[1] = changed('src/pricing.ts', { partial: true });
    pull.first.files.push(changed('img/logo.png', { status: 'added', partial: true, patch: null }));
    const reading = held();
    pull.state.answer = reading.answer;
    await start(page, size, pull, [cause]);
    const words = beside(page).getByText('J’ai vérifié que rien d’autre ne casse.');
    const answers = request(page).getByRole('radio');
    const still = () =>
      Promise.all([words, answers.nth(1), beside(page).getByText('Écrire à l’agent…')].map((one) => one.boundingBox()));
    await expect(section(page).getByRole('status')).toHaveText('Lecture en cours…');
    const before = await still();
    reading.go();
    await expect(rows(page)).toHaveCount(4);
    expect(await still(), 'what is above stays in its place').toEqual(before);

    const { y } = (await section(page).boundingBox())!;
    expect(y).toBeGreaterThanOrEqual(before[0]!.y + before[0]!.height);
    await expect(title(page)).toHaveText('PR 241');
    await expect(section(page).getByText('CI en échec', { exact: true })).toBeVisible();
    await expect(section(page).locator('[data-part=dot]')).toHaveClass(/bg-destructive/);
    await expect(section(page).getByText('attendre la page')).toHaveText('Attendre la page avant de lire les prix', { useInnerText: true });
    await expect(section(page)).toContainText('Sept contrôles sur huit sont verts, « prix » est rouge.');
    expect(await unfolded(page)).toEqual(open);
    await expect(rows(page).nth(0).locator('summary')).toHaveText('src/rates.ts+2 −1à lire');
    await expect(code(page, 'src/rates.ts')).toContainText('+more src/rates.ts');
    await expect(rows(page).nth(1).locator('summary')).toHaveText('src/pricing.tsextraità lire');
    await expect(section(page).getByText('Fleet n’a lu que le début de ce fichier.').filter({ visible: true })).toHaveCount(size === 'three' ? 1 : 0);
    await expect(rows(page).nth(3)).toHaveText('img/logo.pngimageà lire');

    await expect(beside(page).getByRole('button', { name: /^Fermer / })).toHaveCount(0);
    await expect(headline(page)).toBeFocused();
    await rows(page).last().scrollIntoViewIfNeeded();
    for (const n of [0, 1]) await expect(answers.nth(n)).toBeInViewport({ ratio: 1 });
  });

test('The PR of an agent asleep that asks shows and is read like the others', { tag: '@flow' }, async ({ page }) => {
  const today = pulls({ subjects: [{ ...portal, state: 'sleeping' }, search] });
  const { pull, refresh } = await start(page, 'two', today, [cause]);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(rows(page)).toHaveCount(3);
  await expect(section(page)).toContainText('PR 241CI en échec');
  await expect(section(page)).toContainText('« prix » est rouge.');
  pull.first.head = 'e'.repeat(40);
  pull.first.files = [changed('src/other.ts')];
  await refresh();
  await expect(rows(page)).toHaveText([/other\.ts/]);
});

for (const [width, height, clicks, words] of [[1280, 820, 34, 129], [1512, 944, 34, 129], [2560, 1440, 36, 135]])
  test(`AC-1 · the usual morning stays calm at ${width} px with a PR beside`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await day(page, pulls({ ...morning(), prepare: (chat) => seedMessages(chat, 4) }));
    await expect(rows(page)).toHaveCount(3);
    const { columns, fields } = await calm(page, clicks, words);
    expect(columns[0]).toContain('On corrige la cause de la panne');
    expect(columns[1]).toMatch(/On corrige la cause de la panne.* PR 241 CI en échec /);
    expect(fields).toEqual(['Message à Fleet']);
  });

test('On one page it is under the words of its agent, every file folded, and nothing is read before', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page, 'one');
  await refresh();
  expect(pull.calls).toEqual([]);
  await opens(page, 'Iris');
  await expect(rows(page)).toHaveCount(3);
  const words = (await beside(page).locator('[data-target=top]').boundingBox())!;
  expect((await section(page).boundingBox())!.y).toBeGreaterThanOrEqual(words.y + words.height);
  expect(await unfolded(page)).toEqual([]);
  expect(pull.parts()).toEqual(['detail', 'files 1']);
  await rows(page).nth(0).locator('summary').click();
  await expect(code(page, 'src/rates.ts')).toContainText('+more src/rates.ts');
  const { x, width } = (await section(page).boundingBox())!;
  expect([x, x + width], 'from one edge to the other').toEqual([0, 390]);
  await calm(page, 26);
});

test('A red check leads to its page, and the PR to GitHub', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const opened = await links(page);
  await section(page).getByRole('link', { name: 'Ouvrir le contrôle prix dans le navigateur' }).click();
  await github(page).click();
  expect(await opened()).toEqual(['https://ci.example.test/prix', 'https://github.com/atelier/portail/pull/241']);
});

test('A red check keeps its quotation marks at any width, and stays in its column', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.checks = checks('tests de bout en bout (chromium, 3/8)', 'prix');
  await start(page, 'two', pull);
  const sentence = section(page).locator('p', { has: page.getByRole('link', { name: /^Ouvrir le contrôle prix/ }) });
  const wrong = await sentence.evaluate((line) => {
    const mark = document.createRange();
    const texts = document.createTreeWalker(line, NodeFilter.SHOW_TEXT);
    const marks: [Node, number][] = [];
    for (let text = texts.nextNode(); text; text = texts.nextNode())
      for (const { index } of text.textContent!.matchAll(/[«»]/g)) marks.push([text, index]);
    if (marks.length !== 4) return [marks.length + ' marks'];
    return Array.from({ length: 101 }, (_, i) => 160 + 4 * i).filter((width) => {
      line.style.width = width + 'px';
      const links = [...line.querySelectorAll('[role=link]')].map((link) => link.getBoundingClientRect());
      const alone = marks.some(([text, index]) => {
        mark.setStart(text, index);
        mark.setEnd(text, index + 1);
        const at = mark.getBoundingClientRect();
        const beside = (link: DOMRect) =>
          at.top < link.bottom && at.bottom > link.top && Math.min(Math.abs(at.left - link.right), Math.abs(link.left - at.right)) < 12;
        return !links.some(beside);
      });
      return alone || line.scrollWidth > line.clientWidth;
    });
  });
  expect(wrong).toEqual([]);
});

test('A snapshot never reads the PR again, a new commit does and never shows the old changes', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await expect(rows(page)).toHaveCount(3);
  for (let i = 0; i < 3; i++) await refresh();
  expect(pull.parts()).toEqual(['detail', 'files 1']);

  const reading = held();
  pull.state.answer = reading.answer;
  pull.first.head = 'e'.repeat(40);
  pull.first.files = [changed('src/other.ts')];
  await refresh();
  await expect(rows(page)).toHaveCount(0);
  await expect(section(page)).not.toContainText('rouge');
  await expect(section(page).getByRole('status')).toHaveText('Lecture en cours…');
  reading.go();
  await expect(rows(page)).toHaveText([/other\.ts/]);

  const files = held('files');
  pull.state.answer = files.answer;
  pull.first.head = 'f'.repeat(40);
  pull.first.files = [changed('src/last.ts')];
  await refresh();
  await expect(section(page).getByRole('status')).toHaveText('Lecture des fichiers…');
  await expect(rows(page)).toHaveCount(0);
  files.go();
  await expect(rows(page)).toHaveText([/last\.ts/]);
});

test('What leaves with the focus gives it to the title of the page', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page, 'two', pulls(), [cause]);
  const commit = async (head: string, path: string) => {
    pull.first.head = head.repeat(40);
    pull.first.files = [changed(path)];
    await poll(page);
    await expect(rows(page)).toHaveText([new RegExp(path.split('/')[1])]);
  };
  await rows(page).nth(1).locator('summary').focus();
  await commit('a', 'src/other.ts');
  await expect(name(page)).toBeFocused();
  await digit(page, 2);
  const summary = rows(page).first().locator('summary');
  await summary.focus();
  await summary.dispatchEvent('focusout');
  await commit('b', 'src/behind.ts');
  await expect(name(page), 'the window was behind another one').toBeFocused();
  await summary.focus();
  await away(page);
  await commit('d', 'src/after.ts');
  await expect(words(page), 'the owner had left it: what leaves takes no focus back').toBeFocused();
  await github(page).focus();
  await commit('e', 'src/last.ts');
  await expect(github(page), 'what stays keeps it').toBeFocused();
  pull.subjects[0].pr = null;
  await poll(page);
  await expect(section(page)).toHaveCount(0);
  await expect(name(page), 'the whole section').toBeFocused();
});

test('A reply for the commit before is dropped', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh, holdRequest } = await start(page);
  await expect(rows(page)).toHaveCount(3);
  const before = holdRequest('personal');
  await opens(page, 'Nora');
  await expect.poll(before.calls).toBe(1);
  const late = await pull.personal({ number: 240, head: pull.second.head });
  pull.second.head = 'e'.repeat(40);
  pull.second.checks = checks('prix');
  const after = holdRequest('personal');
  await refresh();
  await expect.poll(after.calls).toBe(1);
  before.release(late);
  await refresh();
  await expect(section(page).getByRole('status')).toHaveText('Lecture en cours…');
  after.release(await pull.personal({ number: 240, head: pull.second.head }));
  await expect(section(page)).toContainText('« prix » est rouge.');
});

test('The PR before leaves with its agent, and with the next PR of the same agent', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await expect(rows(page)).toHaveCount(3);
  const second = async (reading: ReturnType<typeof held>) => {
    await expect(title(page)).toHaveText('PR 240');
    await expect(section(page)).toContainText('Brouillon');
    await expect(section(page).getByRole('status')).toHaveText('Lecture en cours…');
    await expect(rows(page)).toHaveCount(0);
    await expect(section(page)).not.toContainText(/prix|rouge/);
    reading.go();
    await expect(rows(page).nth(1)).toContainText('240.ts');
  };
  const other = held();
  pull.state.answer = other.answer;
  await opens(page, 'Nora');
  await second(other);
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('PR 241');

  const next = held();
  pull.state.answer = next.answer;
  pull.second.head = pull.first.head;
  pull.subjects[0].pr = pull.subjects[1].pr;
  await refresh();
  await second(next);
});

test('The checks are read again when the state of the PR moves, and its files stay', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.fact = 'Checks running';
  pull.first.checks = checks().map((check, i) => (i < 3 ? { ...check, status: 'IN_PROGRESS' } : check));
  const { refresh } = await start(page, 'two', pull);
  await expect(section(page)).toContainText('Trois contrôles tournent encore.');
  await expect(section(page).getByText('CI en cours', { exact: true })).toBeVisible();
  await rows(page).nth(2).locator('summary').click();

  const reading = held();
  pull.state.answer = reading.answer;
  pull.calls.length = 0;
  pull.first.fact = 'Checks failed: prix · no fleet thread';
  pull.first.checks = checks('prix');
  await refresh();
  await expect(rows(page)).toHaveCount(3);
  reading.go();
  await expect(section(page)).toContainText('« prix » est rouge.');
  await expect(code(page, 'ci.yml')).toBeVisible();
  pull.first.fact = 'Checks failed: prix · thread prix · working';
  await refresh();
  await refresh();
  expect(pull.parts(), 'the same state, with other words after it').toEqual(['detail']);
});

test('A PR that only changes its base is read again, though it keeps its commit and its state', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  const { refresh } = await start(page, 'two', pull);
  await expect(rows(page).first()).toBeVisible();
  pull.calls.length = 0;
  await refresh();
  expect(pull.parts(), 'nothing moved').toEqual([]);
  pull.first.base = 'd'.repeat(40);
  pull.first.files = many(2, 'after');
  pull.first.updatedAt = new Date(now + 60_000).toISOString();
  await refresh();
  await expect(code(page, 'src/file-0.ts')).toContainText('+more after');
  expect(pull.parts()).toEqual(['detail', 'files 1']);
});

test('Files read on another base are read again, and never join the ones before', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(45, 'before');
  const { refresh } = await start(page, 'two', pull);
  await expect(rows(page)).toHaveCount(20);
  pull.calls.length = 0;
  pull.first.base = 'd'.repeat(40);
  pull.first.files = many(45, 'after');
  pull.first.fact = 'Conflicts with base';
  await refresh();
  await expect(code(page, 'src/file-0.ts')).toContainText('+more after');
  expect(pull.parts()).toEqual(['detail', 'files 1']);
  await more(page).click();
  const after = rows(page).filter({ hasText: 'more after' });
  await hold(page, 'after', 40);

  const reading = held('files 2');
  pull.state.answer = reading.answer;
  pull.calls.length = 0;
  pull.first.base = 'e'.repeat(40);
  pull.first.files = many(45, 'last');
  pull.first.fact = 'Draft';
  await more(page).focus();
  await poll(page);
  await expect.poll(() => pull.parts()).toEqual(['detail', 'files 1', 'files 2']);
  await expect(after, 'they all stay until the others are there').toHaveCount(40);
  await expect(section(page).locator('button[data-waiting]'), 'nobody pressed it this time').toHaveCount(0);
  reading.go();
  await hold(page, 'last', 40);
  await expect(more(page)).toBeFocused();
});

test('Files asked for once the base moved come in the end, and a digit answers meanwhile', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(65, 'first');
  await start(page, 'two', pull, [cause]);
  const read = (words: string) => rows(page).filter({ hasText: 'more ' + words });
  await hold(page, 'first', 20);
  const moves = (base: string, words: string) => {
    pull.calls.length = 0;
    pull.first.base = base.repeat(40);
    pull.first.files = many(65, words);
  };
  moves('d', 'second');
  const reading = held('detail');
  pull.state.answer = reading.answer;
  await enter(more(page));
  await expect.poll(() => pull.parts()).toEqual(['files 2', 'detail']);
  await expect(read('first')).toHaveCount(20);
  await expect(section(page)).toContainText('« prix » est rouge.');
  await expect(section(page)).toContainText('20 fichiers sur 65');
  await expect(section(page).locator('button[data-waiting]')).toBeFocused();
  const chosen = await digit(page, 2);
  reading.go();
  await hold(page, 'second', 40);
  expect(pull.parts()).toEqual(['files 2', 'detail', 'files 1', 'files 2']);
  await expect(chosen, 'the owner is at the question').toBeFocused();

  moves('e', 'third');
  await enter(more(page));
  await hold(page, 'third', 60);
  await expect(rows(page).nth(40).locator('summary')).toBeFocused();

  moves('f', 'last');
  pull.state.answer = (part) => (part === 'detail' ? 'timeout' : undefined);
  await enter(more(page));
  await expect(section(page)).toContainText('La lecture de cette PR a échoué.');
  await expect(read('third'), 'a reading that failed takes nothing').toHaveCount(60);
  await expect(more(page)).toBeFocused();
  await digit(page, 1);
  pull.state.answer = undefined;
  await enter(section(page).getByRole('button', { name: 'Réessayer' }));
  await hold(page, 'last', 65);
  await expect(name(page), 'the button that made it again has left').toBeFocused();
});

test('Files that GitHub had not counted yet are read with the others', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await expect(rows(page)).toHaveCount(3);
  pull.first.files.push(changed('src/late.ts'));
  pull.first.fact = 'Conflicts with base';
  await refresh();
  await expect(rows(page)).toHaveCount(4);
  await expect(more(page)).toHaveCount(0);
});

test('The files being read stay in their place while their base moves', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await rows(page).nth(2).locator('summary').click();
  const line = code(page, 'ci.yml');
  await line.scrollIntoViewIfNeeded();
  const before = await line.boundingBox();
  for (const [base, fact] of [['d', 'Conflicts with base'], ['e', 'Checks failed'], ['f', 'Draft']]) {
    const reading = held('files');
    pull.state.answer = reading.answer;
    pull.calls.length = 0;
    pull.first.base = base.repeat(40);
    pull.first.files[0] = changed('src/rates.ts', {}, base);
    pull.first.fact = fact;
    await refresh();
    await expect.poll(() => pull.parts(), fact).toEqual(['detail', 'files 1']);
    await expect(section(page).getByRole('status'), fact).toHaveCount(0);
    expect(await line.boundingBox(), fact).toEqual(before);
    reading.go();
    await expect(code(page, 'src/rates.ts'), fact).toContainText('+more ' + base);
    expect(await line.boundingBox(), fact).toEqual(before);
  }
});

test('The count and the way to the next files go with the files that show, while another base is read', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(21, 'before');
  const { refresh } = await start(page, 'two', pull);
  const said = '21 fichiers, 20 à lire sur les 20 premiers';
  await expect(count(page)).toHaveText(said);
  const reading = held('files');
  pull.state.answer = reading.answer;
  pull.calls.length = 0;
  Object.assign(pull.first, { base: 'd'.repeat(40), files: many(3, 'after'), fact: 'Conflicts with base' });
  await refresh();
  await expect.poll(() => pull.parts()).toEqual(['detail', 'files 1']);
  await expect(count(page)).toHaveText(said);
  await expect(section(page)).toContainText('20 fichiers sur 21');
  reading.go();
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await expect(more(page)).toHaveCount(0);
});

test('A base that keeps moving stops the reading and leaves a way to the files', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(45, 'day');
  const moves = (at: string) => (part: string) => (part === at ? { version: 1, state: 'changed' } : undefined);
  pull.state.answer = moves('files 1');
  await start(page, 'two', pull, [cause]);
  const read = section(page).getByRole('button', { name: 'Lire les fichiers' });
  await expect(read).toBeVisible();
  expect(pull.parts()).toEqual(['detail', 'files 1', 'detail', 'files 1', 'detail']);
  const reading = held();
  pull.state.answer = reading.answer;
  await enter(read);
  const waits = section(page).locator('button[data-waiting]');
  await expect(waits).toHaveAccessibleName('Lecture…');
  await expect(waits).toBeFocused();
  await expect(section(page).getByRole('status')).toHaveCount(0);
  const chosen = await digit(page, 2);
  reading.go();
  await expect(rows(page)).toHaveCount(20);
  await expect(chosen, 'the owner is at the question').toBeFocused();

  pull.calls.length = 0;
  pull.state.answer = moves('files 2');
  await enter(more(page));
  const again = ['detail', 'files 1', 'files 2'];
  await expect.poll(() => pull.parts()).toEqual(['files 2', ...again, ...again, 'detail']);
  await expect(more(page)).toHaveAttribute('aria-disabled', 'false');
  await expect(more(page)).toBeFocused();
  await expect(rows(page)).toHaveCount(20);
  pull.state.answer = undefined;
  await enter(more(page));
  await expect(rows(page)).toHaveCount(40);
});

for (const size of [2, 3]) test(`Files of a base that moved twice while they were read leave a way to the ${size} new ones`, { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(2, 'before');
  const { refresh } = await start(page, 'two', pull);
  await expect(code(page, 'src/file-0.ts')).toContainText('+more before');
  const moves = async (base: string) => {
    pull.calls.length = 0;
    pull.first.base = base.repeat(40);
    pull.first.files = many(size, base);
    pull.first.updatedAt = new Date(now + base.charCodeAt(0) * 60_000).toISOString();
    await refresh();
  };
  pull.state.answer = (part) => (part === 'files 1' ? { version: 1, state: 'changed' } : undefined);
  await moves('d');
  const read = section(page).getByRole('button', { name: 'Lire les fichiers' });
  await expect(read).toHaveAttribute('aria-disabled', 'false');
  expect(pull.parts()).toEqual(['detail', 'files 1', 'detail', 'files 1', 'detail']);
  await expect(rows(page)).toHaveCount(0);

  // The next move is read as any other.
  pull.state.answer = undefined;
  await moves('e');
  await expect(code(page, 'src/file-0.ts')).toContainText('+more e');
  expect(pull.parts()).toEqual(['detail', 'files 1']);
});

test('A late source gives the state its hour, and promises no reading', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  const reading = held();
  pull.state.answer = reading.answer;
  const { refresh } = await start(page, 'two', pull);
  pull.state.late = true;
  await refresh();
  await expect(section(page).getByText('CI en échec à 08:43', { exact: true })).toBeVisible();
  reading.go();
  const read = section(page).getByRole('button', { name: 'Lire les fichiers' });
  await expect(read).toHaveAttribute('aria-disabled', 'true');
  await expect(section(page).getByRole('status')).toHaveCount(0);
  await read.click({ force: true });
  expect(pull.parts()).toEqual(['detail']);

  pull.state.late = false;
  await refresh();
  await expect(rows(page)).toHaveCount(3);
  await expect(section(page).getByText('CI en échec', { exact: true })).toBeVisible();
});

test('A page that is hidden reads nothing, and reads again when it shows', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await rows(page).nth(1).locator('summary').click();
  /** « Mes PR » opens on the same PR, and reads it for itself. */
  const list = async () => {
    await visit(page, 'Mes PR');
    await expect(page.getByRole('heading', { name: 'Mes PR' })).toBeVisible();
  };
  for (const [red, fact, leave, back] of [
    ['espace', 'Draft', list, () => visit(page, 'Fleet')],
    ['agent', 'Checks failed', () => opens(page, 'Nora'), () => page.keyboard.press('Escape')],
    ['liste', 'Conflicts with base', () => every(page), () => page.keyboard.press('Escape')],
  ] as const) {
    await leave();
    pull.calls.length = 0;
    pull.first.fact = fact;
    pull.first.checks = checks(red);
    await refresh();
    await refresh();
    expect(pull.parts(), red).toEqual([]);
    if (red === 'agent') await name(page).focus();
    await back();
    await expect(section(page)).toContainText(`« ${red} » est rouge.`);
    expect(pull.parts(), red).toEqual(['detail']);
    expect(await unfolded(page), red).toEqual([0, 1]);
  }
});

test('A reading that failed keeps the title and the link, and is made again on demand or when the page shows', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  const fails = (part: string) => (part === 'files 1' ? 'timeout' : undefined);
  pull.state.answer = fails;
  const { refresh } = await start(page, 'two', pull);
  const failed = section(page).getByText('La lecture de cette PR a échoué.');
  await expect(failed).toBeVisible();
  await expect(section(page).getByText('attendre la page avant de lire les prix', { exact: true })).toBeVisible();
  await expect(github(page)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  await refresh();
  expect(pull.parts()).toEqual(['detail', 'files 1']);

  await enter(section(page).getByRole('button', { name: 'Réessayer' }));
  await expect(name(page)).toBeFocused();
  await expect.poll(() => pull.parts()).toEqual(['detail', 'files 1', 'detail', 'files 1']);
  await expect(failed).toBeVisible();
  pull.state.answer = undefined;
  await visit(page, 'Mes PR');
  await visit(page, 'Fleet');
  await expect(rows(page)).toHaveCount(3);
  await expect(failed).toHaveCount(0);
  await expect(section(page)).toContainText('« prix » est rouge.');
});

test('A commit that the snapshot does not know yet is said, without the old one', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.state.answer = () => ({ version: 1, state: 'changed' });
  const { refresh } = await start(page, 'two', pull);
  await expect(section(page)).toContainText('Un nouveau commit vient d’arriver.');
  await refresh();
  expect(pull.parts()).toEqual(['detail']);
  pull.state.answer = undefined;
  pull.first.head = 'e'.repeat(40);
  await refresh();
  await expect(rows(page)).toHaveCount(3);
  await expect(section(page)).toContainText('« prix » est rouge.');

  pull.state.answer = () => ({ version: 1, state: 'changed' });
  pull.first.fact = 'Draft';
  await refresh();
  await expect(section(page)).toContainText('Un nouveau commit vient d’arriver.');
  await expect(rows(page)).toHaveCount(0);
  await expect(section(page)).not.toContainText('rouge');
});

test('A page that cannot open says so, and only under its own PR', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await links(page, true);
  await github(page).click();
  await expect(section(page).getByText(/Ouverture impossible/)).toContainText('/pull/241');
  pull.subjects[0].pr = pull.subjects[1].pr;
  await refresh();
  await expect(title(page)).toHaveText('PR 240');
  await expect(section(page)).not.toContainText('Ouverture impossible');
});

test('Files past the first 20 are one press away, and the keyboard goes on from them', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(21, 'day');
  await start(page, 'two', pull);
  await expect(rows(page)).toHaveCount(20);
  await expect(section(page)).toContainText('20 fichiers sur 21');
  await enter(more(page));
  await expect(rows(page)).toHaveCount(21);
  await expect(rows(page).last().locator('summary')).toBeFocused();
  await expect(more(page)).toHaveCount(0);
});

test('A focus that moved while files were read stays where it is', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(45, 'day');
  await start(page, 'two', pull);
  await expect(rows(page)).toHaveCount(20);
  const reading = held();
  pull.state.answer = reading.answer;
  await more(page).click();
  await expect.poll(() => pull.parts()).toContain('files 2');
  await github(page).focus();
  reading.go();
  await expect(rows(page)).toHaveCount(40);
  await expect(github(page)).toBeFocused();

  const last = held();
  pull.state.answer = last.answer;
  await more(page).click();
  await expect.poll(() => pull.parts()).toContain('files 3');
  await away(page);
  last.go();
  await expect(rows(page)).toHaveCount(45);
  await expect(more(page)).toHaveCount(0);
  await expect(words(page)).toBeFocused();
});

test('What was folded and unfolded comes back with the subject, and with its next commit', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await rows(page).first().locator('summary').click();
  await expect.poll(() => unfolded(page)).toEqual([]);
  await opens(page, 'Nora');
  await expect(rows(page).nth(1)).toContainText('240.ts');
  expect(await unfolded(page), 'the same path in another PR').toEqual([0]);
  for (const n of [0, 1, 2]) await rows(page).nth(n).locator('summary').click();
  await expect.poll(() => unfolded(page)).toEqual([1, 2]);
  await page.keyboard.press('Escape');
  await expect(rows(page).nth(1)).toContainText('241.ts');
  await expect.poll(() => unfolded(page)).toEqual([]);
  await opens(page, 'Nora');
  await expect(rows(page).nth(1)).toContainText('240.ts');
  await expect.poll(() => unfolded(page)).toEqual([1, 2]);
  pull.second.head = 'e'.repeat(40);
  pull.second.files[1] = changed('src/240.ts', {}, 'next');
  await refresh();
  await expect(code(page, 'src/240.ts')).toContainText('+more next');
  expect(await unfolded(page)).toEqual([1, 2]);
});

test('Two pages of the same PR show the same files unfolded', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await expect(rows(page)).toHaveCount(3);
  await visit(page, 'Mes PR');
  await opens(page, 'Iris');
  await expect(rows(page)).toHaveCount(3);
  for (const n of [0, 2]) await rows(page).nth(n).locator('summary').click();
  await expect.poll(() => unfolded(page)).toEqual([2]);
  await page.keyboard.press('Escape');
  await visit(page, 'Fleet');
  await expect(rows(page)).toHaveCount(3);
  expect(await unfolded(page), 'the page at rest, that was under it').toEqual([2]);
  for (const [n, open] of [[1, [1, 2]], [0, [0, 1, 2]], [0, [1, 2]]] as const) {
    await rows(page).nth(n).locator('summary').click();
    await expect.poll(() => unfolded(page)).toEqual(open);
  }

  pull.subjects[1].pr = pull.subjects[0].pr;
  await refresh();
  await opens(page, 'Nora');
  await expect(rows(page)).toHaveCount(3);
  expect(await unfolded(page), 'another agent on the same PR').toEqual([1, 2]);
  // Its page can close before the browser tells the app that the lines of a file folded: that comes after the click.
  await rows(page).nth(2).locator('summary').evaluate((summary: HTMLElement) => {
    summary.click();
    summary.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  });
  await expect(name(page)).not.toContainText('Nora');
  await expect.poll(() => unfolded(page)).toEqual([1]);
});

test('A narrower window keeps what was open, down to one page, and a wider one opens the others', { tag: '@flow' }, async ({ page }) => {
  const { refresh } = await start(page, 'three');
  await expect(rows(page)).toHaveCount(3);
  await page.setViewportSize(sizes.two);
  await refresh();
  expect(await unfolded(page)).toEqual([0, 1, 2]);
  await opens(page, 'Nora');
  await expect(rows(page).nth(1)).toContainText('240.ts');
  expect(await unfolded(page)).toEqual([0]);
  await rows(page).nth(2).locator('summary').click();
  await page.setViewportSize({ width: 900, height: 944 });
  await expect(rows(page)).toHaveCount(3);
  expect(await unfolded(page)).toEqual([0, 2]);
  await page.setViewportSize(sizes.two);
  await expect(rows(page)).toHaveCount(3);
  await expect.poll(() => unfolded(page)).toEqual([0, 2]);
  await page.setViewportSize(sizes.three);
  await expect.poll(() => unfolded(page)).toEqual([0, 1, 2]);
});

const pr = (board: Reading) => board.desktop.missions[0].members[0].pr!;
const mine = (board: Reading) => board.prs!.groups![0].items;
for (const [kind, adjust, state, dot] of [
  ['merged, still listed in Mes PR,', (b) => (pr(b).state = 'MERGED'), 'Fusionnée', /bg-success/],
  ['closed, still listed in Mes PR,', (b) => (pr(b).state = 'CLOSED'), 'Fermée', /border-input/],
  ['of somebody else', (b) => mine(b).shift(), 'Ouverte à 08:43', /border-input/],
  ['ready to merge', (b) => ((b.prs!.groups![0].key = 'merge'), (mine(b)[0].head = null)), 'Prête à fusionner à 08:43', /bg-success/],
  ['without a known commit', (b) => (mine(b)[0].head = null), 'CI en échec à 08:43', /bg-destructive/],
  ['on an older daemon', (b) => (b.desktop.personalDetail = undefined), 'CI en échec à 08:43', /bg-destructive/],
] satisfies [string, (board: Reading) => unknown, string, RegExp][])
  test(`A PR ${kind} is one line and its link`, { tag: '@flow' }, async ({ page }) => {
    const pull = pulls();
    const { refresh } = await start(page, 'two', {
      ...pull,
      adjust(board) {
        pull.adjust(board);
        board.sources[0].stale = true;
        adjust(board);
      },
    });
    await expect(section(page)).toHaveText('PR 241' + state + 'GitHub');
    await expect(section(page).locator('[data-part=dot]')).toHaveClass(dot);
    await expect(github(page)).toBeVisible();
    await refresh();
    expect(pull.calls).toEqual([]);
  });

test('What only GitHub knows is read again every five minutes: a check that ends, a base that moves alone', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.fact = 'Checks running';
  const run = (count: number) => checks().map((check, i) => (i < count ? { ...check, status: 'IN_PROGRESS' } : check));
  pull.first.checks = run(2);
  await start(page, 'two', pull);
  /** The readings of the app itself: nothing moves in them but their hour. */
  const passes = async (minutes: number) => {
    pull.state.minutes = minutes;
    for (let i = 0; i < 2; i++) {
      const { snapshots } = pull.state;
      await page.clock.runFor(5000);
      await expect.poll(() => pull.state.snapshots).toBeGreaterThan(snapshots);
    }
  };
  await expect(section(page)).toContainText('Deux contrôles tournent encore.');
  await expect(rows(page)).toHaveCount(3);
  pull.calls.length = 0;

  // One ends, the other runs: GitHub gives the PR the same state and the same date.
  pull.first.checks = run(1);
  await passes(4);
  expect(pull.parts(), 'not at each snapshot').toEqual([]);
  await passes(6);
  await expect(section(page)).toContainText('Un contrôle tourne encore.');
  await expect(rows(page)).toHaveCount(3);
  await passes(7);
  expect(pull.parts()).toEqual(['detail']);

  pull.first.checks = checks();
  await passes(12);
  await expect(section(page)).toContainText('contrôles sont verts.');
  expect(pull.parts()).toEqual(['detail', 'detail']);

  // Commits land on its base: its state, its date and its own commit stay, its files can change.
  pull.calls.length = 0;
  pull.first.base = 'd'.repeat(40);
  pull.first.files = many(2, 'after');
  await passes(16);
  expect(pull.parts(), 'not before its time').toEqual([]);
  await passes(18);
  await expect(code(page, 'src/file-0.ts')).toContainText('+more after');
  await passes(19);
  expect(pull.parts()).toEqual(['detail', 'files 1']);
});

for (const [hours, moment] of [[1, 'à 07:45.'], [24, 'hier, 08:45.'], [13 * 24, 'le 3 déc.']] as const)
  test(`Checks that ran at an old reading say when: ${moment}`, { tag: '@flow' }, async ({ page }) => {
    const pull = pulls();
    pull.first.checks = [{ name: 'prix', status: 'IN_PROGRESS', url: null }];
    pull.state.at = now - hours * 60 * 60_000;
    await start(page, 'two', pull);
    await expect(section(page).getByText(/tournait encore/)).toHaveText(`Un contrôle tournait encore ${moment}`);
  });

for (const colorScheme of ['light', 'dark'] as const)
  for (const size of ['one', 'three'] as const)
    test(`The section follows the style of the app at ${sizes[size].width} px in ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      const pull = pulls();
      pull.first.files = [
        changed('img/logo.png', { partial: true, patch: null }),
        ...many(24, 'day'.repeat(60)).map((file, i) => ({ ...file, partial: i > 10 })),
      ];
      await start(page, size, pull);
      if (size === 'one') await opens(page, 'Iris');
      for (const name of ['src', 'img']) {
        const fold = folder(page, name).locator('> details');
        if ((await fold.getAttribute('open')) === null) await enter(fold.locator('> summary'));
        await expect(fold).toHaveAttribute('open');
      }
      if (size === 'one') {
        await expect(rows(page)).toHaveCount(20);
        await rows(page).nth(1).locator('summary').click();
        await expect(more(page)).toBeVisible();
        const small = await section(page).locator('summary, button').evaluateAll((all) =>
          all.filter((el) => !el.closest('p') && el.getBoundingClientRect().height < 44).map((el) => el.textContent),
        );
        expect(small, 'too small for a finger').toEqual([]);
      }
      await expect(rows(page)).toHaveCount(20);
      for (const check of [shapes, tinted, faint, unmarked]) expect(await check(page), check.name).toEqual([]);
      expect(await faint(page, 'texts')).toEqual([]);
      await expect(section(page).locator('[data-variant=default]')).toHaveCount(0);
      const summary = rows(page).nth(1).locator('summary');
      await summary.focus();
      await page.keyboard.press('Shift');
      expect(await focusMark(page, summary)).toEqual({ ring: { width: 2, offset: -2, ink: false }, asked: { width: 2, offset: -2, ink: true } });
      const wide = await beside(page).locator('.scroller').evaluateAll((all) => all.some((el) => el.scrollWidth > el.clientWidth));
      expect(wide, 'only the lines of a file go past the edge').toBe(false);
    });

for (const size of ['one', 'two', 'three'] as const)
  test(`The lines that did not change are counted where the code starts, at ${sizes[size].width} px`, { tag: '@flow' }, async ({ page }) => {
    const pull = pulls();
    pull.first.files = [changed('src/rates.ts', { patch: '@@ -2 +2 @@\n-old\n+new\n@@ -1202 +1202 @@\n-day\n+today' })];
    await start(page, size, pull);
    if (size === 'one') await opens(page, 'Iris');
    await expect(rows(page)).toHaveCount(1);
    await unfoldAll(page);
    const lines = code(page, 'src/rates.ts');
    await expect(lines.locator('[data-part=same]')).toHaveText(['1 ligne inchangée', '1 199 lignes inchangées']);
    const apart = () =>
      lines.evaluate((el) => {
        const words = document.createRange();
        words.selectNodeContents(el.querySelector('[data-part=same] > span')!);
        return Math.round(words.getBoundingClientRect().left - el.querySelector('[data-part=number]')!.getBoundingClientRect().right);
      });
    await expect.poll(apart).toBe(0);
  });

test('The changes of a file keep the arrows that scroll them: no column changes, no agent takes their place', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  const patch = ['@@ -0,0 +1,90 @@', ...Array.from({ length: 90 }, (_, i) => `+ligne ${i} ${'x'.repeat(300)}`)].join('\n');
  pull.first.files[0] = changed('src/rates.ts', { patch });
  await start(page, 'three', pull);
  const changes = code(page, 'src/rates.ts');
  await changes.focus();
  const down = await words(page).evaluate((el) => el.scrollTop);
  for (const [key, box, moves] of [
    ['ArrowRight', changes, () => expect.poll(() => changes.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0)],
    ['ArrowLeft', changes, () => expect.poll(() => changes.evaluate((el) => el.scrollLeft)).toBe(0)],
    ['ArrowDown', words(page), () => expect.poll(() => words(page).evaluate((el) => el.scrollTop)).toBeGreaterThan(down)],
    ['ArrowUp', words(page), () => expect.poll(() => words(page).evaluate((el) => el.scrollTop)).toBe(down)],
  ] as const) {
    /** A key pressed after the last step of a scroll, before the browser tells its end, scrolls nothing. */
    const scroll = await box.evaluateHandle((el) => ({
      end: new Promise<void>((done) => el.addEventListener('scrollend', () => done(), { once: true })),
    }));
    await page.keyboard.press(key);
    await moves();
    await expect(changes).toBeFocused();
    await scroll.evaluate(({ end }) => end);
  }
});

test('L marks the file being read and goes on to the next, and two presses in a row count two', { tag: ['@flow', '@diff'] }, async ({ page }) => {
  await start(page);
  const inInk = count(page).locator('.text-foreground');
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await expect(inInk).toHaveText('3 fichiers à lire');
  await expect(section(page).getByRole('button', { name: 'Marquer lu, src/rates.ts', exact: true })).toHaveAttribute('aria-keyshortcuts', 'L');
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  await expect(inInk, 'what is left, and nothing else').toHaveText('2 à lire');
  await expect(readOnes(page)).toHaveText(['src/rates.ts+2 −1lu']);
  expect(await unfolded(page), 'what was read folds, the next one unfolds').toEqual([1]);
  await expect(code(page, 'src/241.ts')).toBeFocused();
  // The second one comes before the page has drawn what the first one did.
  await page.evaluate(() => {
    for (let i = 0; i < 2; i++) document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'l', bubbles: true, cancelable: true }));
  });
  await expect(count(page)).toHaveText('3 fichiers, tous lus');
  await expect(readOnes(page)).toHaveCount(3);
  expect(await unfolded(page)).toEqual([]);
  await expect(rows(page).last().locator('summary'), 'nothing is left: the keyboard stays where it was').toBeFocused();
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, tous lus');
});

test('A key held down marks one file, and each press of two in a row its own', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  for (let i = 0; i < 4; i++) await page.keyboard.down('l');
  await page.keyboard.up('l');
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  for (let i = 0; i < 2; i++) await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, tous lus');
});

test('A key pressed as the files come counts', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const comes = new MutationObserver(() => {
      if (!document.querySelector('[data-part=agent-pull] pre')) return;
      comes.disconnect();
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'l', bubbles: true, cancelable: true }));
    });
    comes.observe(document, { childList: true, subtree: true });
  });
  await start(page);
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
});

test('A file is read for one version of it: what changes again goes back, the others stay read', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  for (const left of ['3 fichiers, 2 à lire', '3 fichiers, 1 à lire']) {
    await page.keyboard.press('l');
    await expect(count(page)).toHaveText(left);
  }
  const commit = async (head: string, words: string) => {
    pull.first.head = head.repeat(40);
    pull.first.files[1] = changed('src/241.ts', {}, words);
    await refresh();
    await expect(rows(page)).toHaveCount(3);
  };
  await commit('a', 'again');
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  await expect(readOnes(page)).toHaveText([/rates\.ts/]);
  await commit('b', 'src/241.ts');
  await expect(count(page), 'the version that was read is back').toHaveText('3 fichiers, 1 à lire');

  // The same file in the PR of another agent is another one to read.
  await opens(page, 'Nora');
  await expect(count(page)).toHaveText('3 fichiers à lire');
});

test('A file whose patch was cut goes back with each commit, for nobody sees what changed past the cut', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = [changed('src/rates.ts', { partial: true }), changed('ci.yml')];
  const { refresh } = await start(page, 'two', pull);
  await expect(count(page)).toHaveText('2 fichiers à lire');
  await page.keyboard.press('l');
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('2 fichiers, tous lus');
  await refresh();
  await expect(count(page), 'the same commit').toHaveText('2 fichiers, tous lus');
  pull.first.head = 'a'.repeat(40);
  await refresh();
  await expect(count(page)).toHaveText('2 fichiers, 1 à lire');
  await expect(readOnes(page)).toHaveText([/ci\.yml/]);

  // Its base goes on: what the PR changes is the same. On another branch it can be more.
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('2 fichiers, tous lus');
  const moves = async (base: string, fact: string) => {
    pull.calls.length = 0;
    Object.assign(pull.first, { base: base.repeat(40), fact });
    await refresh();
    await expect.poll(() => pull.parts()).toEqual(['detail', 'files 1']);
  };
  await moves('d', 'Conflicts with base');
  await expect(count(page)).toHaveText('2 fichiers, tous lus');
  pull.first.baseBranch = 'next';
  await moves('e', 'Draft');
  await expect(count(page)).toHaveText('2 fichiers, 1 à lire');
  await expect(readOnes(page)).toHaveText([/ci\.yml/]);
});

test('What was read stays read on this device, and goes back to read at the press of its button', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  /** Two lines more: once they fold, the button of the next file is where this one was. */
  pull.first.files[0].patch += '\n+one\n+two';
  await start(page, 'two', pull);
  await section(page).getByRole('button', { name: 'Marquer lu' }).dblclick();
  await expect(count(page), 'the button of the next file came under the pointer').toHaveText('3 fichiers, 2 à lire');
  await page.reload();
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  expect(await unfolded(page), 'the first one left').toEqual([1]);
  const first = rows(page).first();
  await expect(first).toHaveText('src/rates.ts+4 −1lu');
  await first.locator('summary').click();
  await first.getByRole('button', { name: 'Remettre à lire' }).click();
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await expect(first.getByRole('button', { name: 'Marquer lu' })).toBeFocused();
  await page.reload();
  await expect(count(page)).toHaveText('3 fichiers à lire');
});

/** Another window of the app, on the same device. */
async function beyond(page: Page, before?: (page: Page) => Promise<unknown>) {
  const other = await page.context().newPage();
  await other.clock.install({ time: now });
  await before?.(other);
  await start(other);
  await expect(rows(other)).toHaveCount(3);
  return other;
}
async function press(page: Page, words: string, path: string) {
  await unfoldAll(page);
  await section(page).getByRole('button', { name: `${words}, ${path}` }).click();
}

test('Two windows keep the marks of each other, and what one of them takes back stays so', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  const other = await beyond(page);
  await press(page, 'Marquer lu', 'src/rates.ts');
  await expect(readOnes(page)).toHaveText([/rates\.ts/]);
  await press(other, 'Marquer lu', 'ci.yml');
  await expect(readOnes(other)).toHaveText([/rates\.ts/, /ci\.yml/]);
  await press(other, 'Remettre à lire', 'src/rates.ts');
  await expect(readOnes(other)).toHaveText([/ci\.yml/]);
  await press(page, 'Marquer lu', 'src/241.ts');
  await expect(readOnes(page)).toHaveText([/241\.ts/, /ci\.yml/]);
  await expect(readOnes(await beyond(page))).toHaveText([/241\.ts/, /ci\.yml/]);
});

test('Marks survive a storage that cannot be read, then one that is full', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await press(page, 'Marquer lu', 'src/rates.ts');
  await expect(readOnes(page)).toHaveText([/rates\.ts/]);
  const other = await beyond(page, (other) =>
    other.addInitScript(() => {
      const host = Object.assign(window, { refused: 'getItem' });
      for (const act of ['getItem', 'setItem'] as const) {
        const does = Storage.prototype[act] as (...asked: string[]) => string | null;
        Object.assign(Storage.prototype, {
          [act](this: Storage, ...asked: string[]) {
            if (asked[0] === 'fleet:files-read' && host.refused === act) throw new Error('refused');
            return does.apply(this, asked);
          },
        });
      }
    }),
  );
  const refuses = (refused = '') => other.evaluate((refused) => void Object.assign(window, { refused }), refused);
  const kept = async (paths: RegExp[], why: string) => expect(readOnes(await beyond(page)), why).toHaveText(paths);

  await expect(count(other)).toHaveText('3 fichiers à lire');
  await press(other, 'Marquer lu', 'src/241.ts');
  await expect(readOnes(other)).toHaveText([/241\.ts/]);
  await kept([/rates\.ts/], 'what cannot be read is not written over');
  await refuses('setItem');
  await press(other, 'Marquer lu', 'ci.yml');
  await expect(readOnes(other)).toHaveText([/rates\.ts/, /241\.ts/, /ci\.yml/]);
  await kept([/rates\.ts/], 'it is full');
  await refuses();
  await press(other, 'Remettre à lire', 'ci.yml');
  await expect(readOnes(other)).toHaveText([/rates\.ts/, /241\.ts/]);
  await kept([/rates\.ts/, /241\.ts/], 'the one that it refused is there too');
});

test('L is a letter where one writes, and an answer keeps its own keys', { tag: '@flow' }, async ({ page }) => {
  await start(page, 'two', pulls(), [cause]);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await beside(page).getByRole('button', { name: /^Écrire à l’agent/ }).click();
  await page.keyboard.type('Le total');
  await expect(beside(page).getByRole('textbox').and(page.locator(':focus'))).toHaveValue('Le total');
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await name(page).focus();
  await digit(page, 2);
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await name(page).focus();
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
});

for (const [kind, asked] of [['its question', cause], ['its whole text', { ...cause, text: rule.text }]] as const)
  test(`L reads from the title of a request that tells ${kind}, and from the name in it`, { tag: '@flow' }, async ({ page }) => {
    await start(page, 'two', pulls(), [asked]);
    await expect(count(page)).toHaveText('3 fichiers à lire');
    await request(page).getByRole('heading', { level: 2 }).focus();
    await page.keyboard.press('l');
    await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
    await request(page).locator('[data-part=door]').focus();
    await page.keyboard.press('l');
    await expect(count(page)).toHaveText('3 fichiers, 1 à lire');
  });

test('L does nothing behind a dialog, nor for a page that is hidden, nor once single keys are off', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await rows(page).first().locator('summary').click();
  await expect.poll(() => unfolded(page)).toEqual([]);
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  const letters = help.getByRole('checkbox', { name: /Raccourcis à une touche/ });
  await page.keyboard.press('?');
  await expect(letters).toBeVisible();
  await help.getByRole('button', { name: /^Fermer/ }).focus();
  await page.keyboard.press('l');
  await page.keyboard.press('Escape');
  await expect(help).toHaveCount(0);
  expect(await unfolded(page), 'it led nowhere behind the dialog').toEqual([]);

  // The page of Iris is under the one of Nora, and was there first.
  await opens(page, 'Nora');
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  await page.keyboard.press('Escape');
  await expect(name(page)).toHaveText('Iris');
  await expect(count(page)).toHaveText('3 fichiers à lire');
  expect(await unfolded(page)).toEqual([]);

  await rows(page).first().locator('summary').click();
  const mark = section(page).getByRole('button', { name: 'Marquer lu' });
  await expect(mark).toHaveText('Marquer luL');
  await page.keyboard.press('?');
  await letters.uncheck();
  await page.keyboard.press('Escape');
  await expect(help).toHaveCount(0);
  await name(page).focus();
  await page.keyboard.press('l');
  await expect(mark, 'a key that does nothing is not told').toHaveText('Marquer lu');
  await expect(mark).not.toHaveAttribute('aria-keyshortcuts');
  await expect(count(page)).toHaveText('3 fichiers à lire');
});

test('Nothing is marked that did not show: L leads there first, and a file starts under what stands over it', { tag: '@flow' }, async ({ page }) => {
  const said = Array.from({ length: 60 }, (_, i) => `Point ${i}.`).join('\n\n');
  const pull = pulls({ subjects: [{ ...portal, said }, search] });
  const patch = ['@@ -0,0 +1,60 @@', ...Array.from({ length: 60 }, (_, i) => '+ligne ' + i)].join('\n');
  pull.first.files = ['a.ts', 'b.ts', 'c.ts'].map((path) => changed(path, { patch }));
  await start(page, 'two', pull);
  const all = '3 fichiers à lire';
  await expect(count(page)).toHaveText(all);
  expect(await unfolded(page)).toEqual([0]);
  await expect(code(page, 'a.ts'), 'it is under a long text').not.toBeInViewport();
  /** What stands over it is at the top of the page, whole, and touches it. */
  const top = async (path: string, over: Locator) => {
    await expect(code(page, path)).toBeFocused();
    const places = async () => {
      const [from, first, file] = [await words(page).boundingBox(), await over.boundingBox(), await rows(page).filter({ hasText: path }).boundingBox()];
      return [first!.y - from!.y, file!.y - first!.y - first!.height].map(Math.round);
    };
    await expect.poll(places, `${path} is under what stands over it`).toEqual([0, 0]);
  };
  await page.keyboard.press('l');
  const heading = section(page).getByRole('heading', { name: 'Changement' }).locator('..');
  await top('a.ts', heading);
  await expect(count(page)).toHaveText(all);

  // The keyboard stays on a file that the wheel takes away: it comes back first.
  await words(page).hover();
  await page.mouse.wheel(0, -20_000);
  await expect(code(page, 'a.ts')).not.toBeInViewport();
  await page.keyboard.press('l');
  await top('a.ts', heading);
  await expect(count(page)).toHaveText(all);
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  expect(await unfolded(page)).toEqual([1]);
  await top('b.ts', rows(page).first());

  // Folded, it does not show either. What the owner unfolded folds once it is read, as the others.
  await rows(page).nth(1).locator('summary').click();
  await expect.poll(() => unfolded(page)).toEqual([]);
  await name(page).focus();
  await page.keyboard.press('l');
  await top('b.ts', rows(page).first());
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  const last = rows(page).nth(2).locator('summary');
  await last.focus();
  await expect(last).toBeInViewport({ ratio: 1 });
  await page.keyboard.press('l');
  await expect(code(page, 'c.ts'), 'a file that has the keyboard is the one').toBeFocused();
  await expect(code(page, 'c.ts')).toBeInViewport();
  await expect(count(page), 'folded, it only shows').toHaveText('3 fichiers, 2 à lire');
  await page.keyboard.press('l');
  await expect(readOnes(page)).toHaveText([/a\.ts/, /c\.ts/]);
  await expect(code(page, 'b.ts'), 'the one left is above').toBeFocused();
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, tous lus');
  expect(await unfolded(page)).toEqual([]);
});

/** Sixty new lines, higher than the page. */
const long = (words: string) => ['@@ -0,0 +1,60 @@', ...Array.from({ length: 60 }, (_, i) => `+${words} ${i}`)].join('\n');

const longComment = '/* RepereDuDiff ' + 'des mots dans le code '.repeat(16) + '*/';
const uneven = () => {
  const pull = pulls();
  const patch = (n: number, line: (i: number) => string) =>
    [`@@ -0,0 +1,${n} @@`, ...Array.from({ length: n }, (_, i) => '+' + line(i))].join('\n');
  pull.first.files = [
    changed('a.ts', { patch: patch(120, (i) => `const avant = ${i};`) }),
    changed('b.ts'),
    changed('c.ts', { patch: patch(160, (i) => i ? `// ligne ${i}` : longComment) }),
  ];
  return pull;
};

async function diffPositions(page: Page, skipped?: boolean) {
  const lines = section(page).locator('.lines');
  await expect(lines).toHaveCount(3);
  const invisible = () => lines.evaluateAll((blocks) =>
    [blocks[0], blocks[2]].map((block) => !block.querySelector('code')!.checkVisibility({ contentVisibilityAuto: true })),
  );
  const scroll = words(page);
  const geometry = () => scroll.evaluate((pane) => ({
    height: pane.scrollHeight,
    blocks: [...pane.querySelectorAll('.lines')].map((block) => {
      const { top, height } = block.getBoundingClientRect();
      return [top - pane.getBoundingClientRect().top + pane.scrollTop, height];
    }),
  }));
  await scroll.evaluate((pane) => { pane.scrollTop = 0; });
  if (skipped) await expect.poll(invisible).toEqual([false, true]);
  else if (skipped === false) expect(await invisible()).toEqual([false, false]);
  let before = await geometry();
  await expect(async () => {
    const last = before;
    before = await geometry();
    expect(before).toEqual(last);
  }, 'the page has settled').toPass();
  for (const index of [2, 0]) {
    const positions = await scroll.evaluate(async (pane, index) => {
      const block = pane.querySelectorAll('.lines')[index];
      const { top: row, height } = block.getBoundingClientRect();
      pane.scrollTop += row - pane.getBoundingClientRect().top - 100 + (index === 2 ? height / 2 : 0);
      const top = pane.scrollTop;
      const frames = [];
      const paints = [];
      for (let i = 0; i < 4; i++) {
        await new Promise((done) => requestAnimationFrame(done));
        frames.push(pane.scrollTop - top);
        paints.push(block.querySelector('code')!.checkVisibility({ contentVisibilityAuto: true }));
      }
      return { frames, paints };
    }, index);
    expect(positions.frames).toEqual([0, 0, 0, 0]);
    if (skipped) expect(positions.paints).toEqual([true, true, true, true]);
    if (skipped) await expect.poll(invisible).toEqual(index === 2 ? [true, false] : [false, true]);
    expect(await geometry()).toEqual(before);
  }
}

for (const size of ['two', 'one'] as const) {
  test(`Uneven changes keep their places while scrolling in a ${size}-column window`, { tag: ['@flow', '@diff', '@diff-layout'] }, async ({ page, browserName }) => {
    await start(page, size, uneven());
    if (size === 'one') await opens(page, 'Iris');
    await expect(rows(page)).toHaveCount(3);
    await unfoldAll(page);
    const skipped = browserName === 'chromium' ? true : undefined;
    await diffPositions(page, skipped);
    const last = code(page, 'c.ts');
    const number = last.locator('[data-part=number]').first();
    const show = () => last.evaluate((pre) => pre.parentElement!.scrollIntoView({ block: 'start' }));
    await show();
    await expect(last).toHaveAttribute('data-after');
    const left = (await number.boundingBox())!.x;
    await last.evaluate((pre) => { pre.scrollLeft = pre.scrollWidth; });
    await expect(last).not.toHaveAttribute('data-after');
    expect((await number.boundingBox())!.x).toBe(left);
    await diffPositions(page, skipped);
    await show();
    await expect.poll(() => last.evaluate((pre) => pre.scrollLeft)).toBeGreaterThan(0);
    await expect(last).not.toHaveAttribute('data-after');
    if (size === 'two') {
      await words(page).evaluate((pane) => { pane.scrollTop = 0; });
      await page.setViewportSize({ ...sizes.two, width: sizes.three.width });
      await diffPositions(page);
    }
  });
}

test('Offscreen diffs resize with the text at the same width', { tag: ['@flow', '@diff', '@diff-layout'] }, async ({ page, browserName }) => {
  await start(page, 'two', uneven());
  await expect(rows(page)).toHaveCount(3);
  await unfoldAll(page);
  const last = code(page, 'c.ts');
  if (browserName === 'chromium') {
    await expect.poll(() => last.evaluate((pre) => pre.checkVisibility({ contentVisibilityAuto: true }))).toBe(false);
  }
  const box = () => last.evaluate((pre) => {
    const { width, height } = pre.parentElement!.getBoundingClientRect();
    return { width, height };
  });
  const before = await box();
  await page.evaluate(() => { document.documentElement.style.fontSize = '20px'; });
  await expect.poll(async () => (await box()).height).toBeGreaterThan(before.height * 1.2);
  expect((await box()).width).toBe(before.width);
  await diffPositions(page, browserName === 'chromium' ? true : undefined);
});

test('Uneven changes keep their places on a phone, and a tap reads one file at a time', { tag: ['@flow', '@diff'] }, async ({ browser, browserName }) => {
  const context = await browser.newContext({ ...large, reducedMotion: 'reduce' });
  try {
    const page = await context.newPage();
    await pocket(page);
    await day(page, uneven());
    await find(page, 'Iris');
    await expect(rows(page)).toHaveCount(3);
    await unfoldAll(page);
    await diffPositions(page, browserName === 'chromium' ? true : undefined);
    await section(page).getByRole('button', { name: 'Marquer lu, a.ts' }).tap();
    await expect(code(page, 'a.ts')).toHaveCount(0);
    await expect(code(page, 'b.ts')).toBeInViewport();
    await section(page).getByRole('button', { name: 'Marquer lu, b.ts' }).tap();
    await expect(code(page, 'c.ts')).toBeInViewport();
    await section(page).getByRole('button', { name: 'Marquer lu, c.ts' }).tap();
    expect(await unfolded(page)).toEqual([]);
  } finally {
    await context.close();
  }
});

test('Browser search finds and selects a skipped diff comment', { tag: '@flow' }, async ({ page }) => {
  await start(page, 'two', uneven());
  await expect(rows(page)).toHaveCount(3);
  await unfoldAll(page);
  const comment = code(page, 'c.ts').locator('[data-code=note]').first();
  await expect.poll(() => comment.evaluate((line) => line.checkVisibility({ contentVisibilityAuto: true }))).toBe(false);
  const selected = await page.evaluate(() => {
    const host = window as unknown as { find(text: string): boolean };
    if (!host.find('RepereDuDiff')) return;
    const selection = getSelection()!;
    return [selection.toString(), selection.anchorNode?.parentElement?.closest('pre')?.ariaLabel];
  });
  expect(selected).toEqual(['RepereDuDiff', 'Changements de c.ts']);
});

test('Offscreen diff text is in the Chromium screen-reader tree', { tag: '@flow' }, async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM_PATH,
    args: ['--force-renderer-accessibility=screen-reader'],
  });
  try {
    const page = await browser.newPage({ reducedMotion: 'reduce' });
    await start(page, 'two', uneven());
    await expect(rows(page)).toHaveCount(3);
    await unfoldAll(page);
    const comment = code(page, 'c.ts').locator('[data-code=note]').first();
    await expect(comment).not.toBeInViewport();
    const cdp = await page.context().newCDPSession(page);
    const { nodes } = await cdp.send('Accessibility.getFullAXTree');
    expect(nodes.some(({ name, ignored }) => !ignored && String(name?.value).includes('RepereDuDiff'))).toBe(true);
  } finally {
    await browser.close();
  }
});

test('Uneven changes still scroll and advance without content visibility support', { tag: ['@flow', '@diff'] }, async ({ page, browserName }) => {
  await page.addInitScript(() => {
    const supports = CSS.supports.bind(CSS) as (...what: string[]) => boolean;
    CSS.supports = (...what: string[]) => !what[0].includes('content-visibility') && supports(...what);
  });
  await start(page, 'two', uneven());
  await expect(rows(page)).toHaveCount(3);
  await unfoldAll(page);
  await diffPositions(page, browserName === 'chromium' ? false : undefined);
  await section(page).getByRole('button', { name: 'Marquer lu, a.ts' }).click();
  await expect(code(page, 'b.ts')).toBeFocused();
});

/** Three files unfolded under a long text: the first one and the last one are higher than the page. */
async function longOnes(page: Page, last = changed('c.ts', { patch: long('ligne') })) {
  const pull = pulls({ subjects: [{ ...portal, said: Array.from({ length: 60 }, (_, i) => `Point ${i}.`).join('\n\n') }, search] });
  pull.first.files = [changed('a.ts', { patch: long('ligne') }), changed('b.ts'), last];
  await start(page, 'two', pull);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await unfoldAll(page);
  await expect(code(page, 'b.ts')).toBeAttached();
  return pull;
}
/** Another base or another commit: other changes take the place of the ones of a file, line for line. */
async function replaces(page: Page, pull: ReturnType<typeof pulls>, by: 'base' | 'head', { lines, nth = 0 }: { lines?: typeof long; nth?: number } = {}) {
  const { path } = pull.first.files[nth];
  pull.first.files[nth] = changed(path, lines && { patch: lines('autre') }, 'autre');
  Object.assign(pull.first, { [by]: 'd'.repeat(40), fact: 'Conflicts with base' });
  await poll(page);
  await expect(code(page, path)).toContainText('autre');
}

test('L marks the file whose last line shows, before the next one that shows whole', { tag: ['@flow', '@diff'] }, async ({ page }) => {
  await longOnes(page);
  await name(page).focus();
  const left = async () => {
    const [lines, from] = [await code(page, 'a.ts').boundingBox(), await words(page).boundingBox()];
    return Math.round(lines!.y + lines!.height - from!.y);
  };
  await words(page).evaluate((el, by) => (el.scrollTop += by), (await left()) - 24);
  await expect.poll(left, 'its last line, and what is under it').toBe(24);
  await expect(code(page, 'b.ts')).toBeInViewport({ ratio: 1 });
  await page.keyboard.press('l');
  await expect(readOnes(page)).toHaveText([/a\.ts/]);
});

test('A file starts at its own row after one that stays open', { tag: '@flow' }, async ({ page }) => {
  await longOnes(page);
  const lines = code(page, 'c.ts');
  await lines.focus();
  await expect(lines).toBeInViewport();
  await words(page).hover();
  await page.mouse.wheel(0, -20_000);
  await expect(lines).not.toBeInViewport();
  await page.keyboard.press('l');
  await expect.poll(async () => Math.round((await rows(page).last().boundingBox())!.y - (await words(page).boundingBox())!.y)).toBe(0);
  await expect(count(page)).toHaveText('3 fichiers à lire');
});

for (const key of ['Enter', ' '])
  test(`${key === ' ' ? 'Space' : key} marks nothing out of view: it brings its button back`, { tag: '@flow' }, async ({ page }) => {
    await longOnes(page);
    const mark = section(page).getByRole('button', { name: 'Marquer lu, b.ts' });
    await mark.focus();
    await expect(mark).toBeInViewport({ ratio: 1 });
    await words(page).hover();
    await page.mouse.wheel(0, -20_000);
    await expect(mark).not.toBeInViewport();
    await page.keyboard.press(key);
    await expect(mark).toBeInViewport({ ratio: 1 });
    await expect(count(page)).toHaveText('3 fichiers à lire');
    await page.keyboard.press(key);
    await expect(readOnes(page)).toHaveText([/b\.ts/]);
  });

for (const [kind, last, tells] of [
  ['its lines', undefined, 'ligne 0'],
  ['what is said in place of its lines', changed('c.png', { partial: true, patch: null }), 'Une image, sans ligne à montrer.'],
] as const)
  test(`L leads to ${kind} when the row of a file is alone on the page`, { tag: '@flow' }, async ({ page }) => {
    await longOnes(page, last);
    const row = rows(page).last().locator('summary');
    await row.focus();
    await row.evaluate((el) => el.scrollIntoView({ block: 'end' }));
    await expect(row).toBeInViewport({ ratio: 1 });
    const covered = () =>
      rows(page).last().getByText(tells).evaluate((words) => {
        const { left, top } = words.getBoundingClientRect();
        return !words.contains(document.elementFromPoint(left + 60, top + 14));
      });
    await expect.poll(covered, 'its first line is under the field').toBe(true);
    await page.keyboard.press('l');
    await expect.poll(covered).toBe(false);
    await expect(count(page)).toHaveText('3 fichiers à lire');
    await page.keyboard.press('l');
    await expect(readOnes(page)).toHaveText([/^c\./]);
  });

test('L leads to the lines of a file when only the count over them shows', { tag: '@flow' }, async ({ page }) => {
  await longOnes(page, changed('c.ts', { patch: '@@ -2 +2 @@\n-old\n+new' }));
  const lines = code(page, 'c.ts');
  await rows(page).last().locator('summary').evaluate((row) => row.focus({ preventScroll: true }));
  /** How much of them is over the field: the count takes 32 px, and each line 20 px more. */
  const over = async () => Math.round((await beside(page).locator('.foot').boundingBox())!.y - (await lines.boundingBox())!.y);
  await words(page).evaluate((el, by) => (el.scrollTop += by), 40 - (await over()));
  await expect.poll(over, 'the first line is under it, but for its top').toBe(40);
  await expect(lines).toHaveText(/^1 ligne inchangée/);
  await page.keyboard.press('l');
  await expect(lines).toBeFocused();
  await expect.poll(over).toBeGreaterThanOrEqual(72);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await page.keyboard.press('l');
  await expect(readOnes(page)).toHaveText([/^c\./]);
});

for (const [way, key] of [['Enter', 'Enter'], ['Space', ' '], ['L', 'l']])
  test(`${way} marks no changes that came after the keyboard: it leads to them first`, { tag: '@flow' }, async ({ page }) => {
    const pull = await longOnes(page);
    const mark = section(page).getByRole('button', { name: 'Marquer lu, a.ts' });
    const come = async () => {
      await mark.focus();
      await expect(mark).toBeInViewport({ ratio: 1 });
    };
    await come();
    await replaces(page, pull, 'base', { lines: long });
    await expect(mark).toBeFocused();
    await page.keyboard.press(key);
    await expect(code(page, 'a.ts')).toBeFocused();
    await expect(rows(page).first().locator('summary'), 'from its start').toBeInViewport({ ratio: 1 });
    await expect(count(page)).toHaveText('3 fichiers à lire');
    if (key !== 'l') await come();
    await page.keyboard.press(key);
    await expect(readOnes(page)).toHaveText([/a\.ts/]);
  });

test('Changes that came while the lines were away show once, then L marks them', { tag: '@flow' }, async ({ page }) => {
  const pull = await longOnes(page);
  const lines = code(page, 'a.ts');
  await lines.focus();
  await expect(lines).toBeInViewport();
  await words(page).hover();
  await page.mouse.wheel(0, -20_000);
  await expect(lines).not.toBeInViewport();
  await replaces(page, pull, 'base', { lines: long });
  await page.keyboard.press('l');
  await expect(lines).toBeInViewport();
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await page.keyboard.press('l');
  await expect(readOnes(page)).toHaveText([/a\.ts/]);
});

test('L leads back to the file that the keyboard was in, once another commit has changed it', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page, 'three');
  await code(page, 'src/241.ts').focus();
  await replaces(page, pull, 'head', { nth: 1 });
  await expect(name(page), 'the files left with the focus').toBeFocused();
  await page.keyboard.press('l');
  await expect(code(page, 'src/241.ts'), 'not the first one that shows').toBeFocused();
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await page.keyboard.press('l');
  await expect(readOnes(page)).toHaveText([/241\.ts/]);
});

test('L marks nothing in the place of a file that another commit took away', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page, 'three');
  await code(page, 'src/241.ts').focus();
  pull.first.files.splice(1, 1);
  await replaces(page, pull, 'head');
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('l');
  await expect(code(page, 'src/rates.ts')).toBeFocused();
  await expect(count(page)).toHaveText('2 fichiers à lire');
  await page.keyboard.press('l');
  await expect(readOnes(page)).toHaveText([/rates\.ts/]);
});

/** Where the pointer is, without a move. */
async function click(page: Page) {
  await page.mouse.down();
  await page.mouse.up();
}
for (const [kind, by] of [['base', 'base'], ['commit', 'head']] as const)
  test(`A click marks no changes that another ${kind} put under a hand at rest`, { tag: '@flow' }, async ({ page }) => {
    const { pull } = await start(page);
    const mark = section(page).getByRole('button', { name: 'Marquer lu, src/rates.ts' });
    await mark.hover();
    const before = await mark.boundingBox();
    await replaces(page, pull, by);
    expect(await mark.boundingBox(), 'the button is under the pointer').toEqual(before);
    await click(page);
    await expect(code(page, 'src/rates.ts')).toBeFocused();
    await expect(count(page)).toHaveText('3 fichiers à lire');
    await click(page);
    await expect(readOnes(page)).toHaveText([/rates\.ts/]);
  });

const mark = (page: Page, path: string) => section(page).getByRole('button', { name: 'Marquer lu, ' + path });
/** Puts the pointer on a control, or `up` from it, and tells the button that is there from then on, without a move. */
async function rests(control: Locator, up = 0) {
  const { x, y, width, height } = (await control.boundingBox())!;
  const at = [x + width / 2, y + height / 2 - up];
  await control.page().mouse.move(at[0], at[1]);
  return () => control.page().evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest('button')?.getAttribute('aria-label'), at);
}
for (const [kind, by] of [['base', 'base'], ['commit', 'head']] as const)
  test(`A click marks no other file that another ${kind} put under a hand at rest`, { tag: '@flow' }, async ({ page }) => {
    const { pull } = await start(page);
    const under = await rests(mark(page, 'src/rates.ts'));
    pull.first.files.shift();
    await replaces(page, pull, by);
    await expect.poll(under).toBe('Marquer lu, src/241.ts');
    await click(page);
    await expect(code(page, 'src/241.ts')).toBeFocused();
    await expect(count(page)).toHaveText('2 fichiers à lire');
    await click(page);
    await expect(readOnes(page)).toHaveText([/241\.ts/]);
  });

/** Two lines more, which are as high as the row of a file: once they fold, the button of the next one is where this one was. */
const longerOf = (words: string) => changed('', {}, words).patch + '\n+one\n+two';
function longer() {
  const pull = pulls();
  pull.first.files[0].patch = longerOf('src/rates.ts');
  return pull;
}

test('A click marks no file whose button came under a hand that was on its lines', { tag: '@flow' }, async ({ page }) => {
  const pull = longer();
  await start(page, 'two', pull);
  const { height } = (await code(page, 'src/rates.ts').locator('[data-part=code-line]').last().boundingBox())!;
  const under = await rests(mark(page, 'src/rates.ts'), 2 * height);
  expect(await under()).toBeUndefined();
  await replaces(page, pull, 'base');
  await expect.poll(under).toBe('Marquer lu, src/rates.ts');
  await click(page);
  await expect(code(page, 'src/rates.ts')).toBeFocused();
  await expect(count(page)).toHaveText('3 fichiers à lire');
});

test('A hand that moves on the button that came under it marks the file with one click', { tag: '@flow' }, async ({ page }) => {
  const pull = longer();
  await start(page, 'two', pull);
  const { height } = (await code(page, 'src/rates.ts').locator('[data-part=code-line]').last().boundingBox())!;
  const under = await rests(mark(page, 'src/rates.ts'), 2 * height);
  await replaces(page, pull, 'base');
  await expect.poll(under).toBe('Marquer lu, src/rates.ts');
  const { x, y, width, height: tall } = (await mark(page, 'src/rates.ts').boundingBox())!;
  await page.mouse.move(x + width / 2 + 3, y + tall / 2);
  await click(page);
  await expect(readOnes(page)).toHaveText([/rates\.ts/]);
});

test('A click marks the next file once L has put its button under a hand at rest', { tag: '@flow' }, async ({ page }) => {
  await start(page, 'two', longer());
  const under = await rests(mark(page, 'src/rates.ts'));
  await page.keyboard.press('l');
  await expect.poll(under).toBe('Marquer lu, src/241.ts');
  await click(page);
  await expect(readOnes(page)).toHaveText([/rates\.ts/, /241\.ts/]);
});

test('A click marks no file that L led to before the hand went to another one', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page, 'three');
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await page.keyboard.press('l');
  await expect(code(page, 'src/241.ts')).toBeFocused();
  const under = await rests(mark(page, 'ci.yml'));
  /** The file over them unfolds: it is as high as the row of the next one and what it holds. */
  await replaces(page, pull, 'base', { lines: longerOf });
  await expect.poll(under).toBe('Marquer lu, src/241.ts');
  await click(page);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await click(page);
  await expect(readOnes(page)).toHaveText([/241\.ts/]);
});

test('The hand is on the next file once a click has put its button there, in the version of that moment', { tag: '@flow' }, async ({ page }) => {
  const pull = longer();
  await start(page, 'two', pull);
  await mark(page, 'src/rates.ts').click();
  await expect(mark(page, 'src/241.ts'), 'the page put it under a pointer that did not move').toHaveAttribute('data-still');
  await replaces(page, pull, 'base', { nth: 1 });
  await click(page);
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  await click(page);
  await expect(readOnes(page)).toHaveText([/rates\.ts/, /241\.ts/]);
});

test('The press that would have put a file back marks nothing once its other changes are to read', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page);
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await page.keyboard.press('l');
  const first = rows(page).first();
  await expect(first).toHaveText(/lu$/);
  await first.locator('summary').click();
  await first.getByRole('button', { name: 'Remettre à lire' }).focus();
  await replaces(page, pull, 'base');
  await expect(first.getByRole('button', { name: 'Marquer lu' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(code(page, 'src/rates.ts')).toBeFocused();
  await expect(count(page)).toHaveText('3 fichiers à lire');
});

for (const [who, come] of [
  ['The hand that comes', (mark) => mark.click()],
  ['The keyboard that comes', async (mark) => {
    await mark.page().keyboard.press('Tab');
    await expect(mark).toBeFocused();
    await mark.page().keyboard.press('Enter');
  }],
  ['L from out of the files', async (mark) => {
    await name(mark.page()).focus();
    await mark.page().keyboard.press('l');
  }],
] satisfies [string, (mark: Locator) => Promise<void>][])
  test(`${who} after the other changes marks them at once`, { tag: '@flow' }, async ({ page }) => {
    const { pull } = await start(page);
    const mark = section(page).getByRole('button', { name: 'Marquer lu, src/rates.ts' });
    await mark.hover();
    await title(page).hover();
    await code(page, 'src/rates.ts').focus();
    await replaces(page, pull, 'base');
    await come(mark);
    await expect(readOnes(page)).toHaveText([/rates\.ts/]);
  });

test.describe('Under a finger', () => {
  test.use({ hasTouch: true });
  test('A tap comes and presses at once: it marks the changes that are there', { tag: '@flow' }, async ({ page }) => {
    const { pull } = await start(page);
    const first = rows(page).first();
    const mark = first.getByRole('button', { name: 'Marquer lu' });
    await mark.tap();
    await expect(first).toHaveText(/lu$/);
    await first.locator('summary').tap();
    await expect(first.getByRole('button', { name: 'Remettre à lire' })).toBeVisible();
    await replaces(page, pull, 'base');
    await mark.tap();
    await expect(readOnes(page)).toHaveText([/rates\.ts/]);
  });
});

test('A file shows under one whose name is higher than the page', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = [changed('un-dossier/'.repeat(180) + 'a.ts'), changed('b.ts', { patch: long('ligne') }), changed('c.ts')];
  await start(page, 'one', pull);
  await opens(page, 'Iris');
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await rows(page).first().locator('summary').focus();
  await page.keyboard.press('l');
  await expect(code(page, 'un-dossier/'.repeat(180) + 'a.ts'), 'its own lines are under that name').toBeInViewport();
  await expect(count(page)).toHaveText('3 fichiers à lire');
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, 2 à lire');
  await expect(rows(page).nth(1).locator('summary')).toBeInViewport({ ratio: 1 });
  await expect(code(page, 'b.ts').getByText('ligne 9')).toBeInViewport({ ratio: 1 });
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('3 fichiers, 1 à lire');
});

test('The lines fade as far as they go on, also once others take their place', { tag: '@flow' }, async ({ page }) => {
  const { pull, refresh } = await start(page);
  const lines = code(page, 'src/rates.ts');
  await expect(lines).not.toHaveAttribute('data-after');
  for (const [base, words] of [['d', 'long '.repeat(80)], ['e', 'short']]) {
    Object.assign(pull.first, { base: base.repeat(40), fact: 'Checks failed: ' + base });
    pull.first.files[0] = changed('src/rates.ts', {}, words);
    await refresh();
    await expect(lines).toContainText('+new ' + words.trim());
    if (words === 'short') await expect(lines).not.toHaveAttribute('data-after');
    else await expect(lines).toHaveAttribute('data-after');
  }
});

test('The file that L unfolds stays under the eyes in a page that follows its end', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(12, 'day');
  pull.first.files[1] = changed('src/file-1.ts', { patch: ['@@ -0,0 +1,24 @@', ...Array.from({ length: 24 }, (_, i) => '+ligne ' + i)].join('\n') });
  await start(page, 'two', pull);
  await expect(count(page)).toHaveText('12 fichiers à lire');
  await beside(page).getByRole('button', { name: /^Écrire à l’agent/ }).click();
  await page.keyboard.type('Corrige la cause.');
  await page.keyboard.press('Enter');
  const left = () => words(page).evaluate((el) => Math.round(el.scrollHeight - el.clientHeight - el.scrollTop));
  await expect.poll(left, 'the page follows its end').toBe(0);
  await rows(page).first().locator('summary').focus();
  await page.keyboard.press('l');
  await expect(code(page, 'src/file-1.ts')).toBeFocused();
  await expect(rows(page).nth(1).locator('summary')).toBeInViewport({ ratio: 1 });
  await poll(page);
  await expect(rows(page).nth(1).locator('summary')).toBeInViewport({ ratio: 1 });
});

test('Over twelve files they are read by folder, and what a tool wrote is last and never to read', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = [
    changed('package-lock.json'),
    ...[...'abcdefg'].map((name) => changed(`src/components/${name}.ts`)),
    ...['about', 'contact'].map((name) => changed(`src/pages/${name}.ts`)),
    changed('README.md'),
    changed('tests/__screenshots__/home.png', { status: 'added', partial: true, patch: null }),
    changed('tests/home.spec.ts'),
  ];
  await start(page, 'two', pull);
  const folders = folder(page).locator('> details > summary');
  await expect(folders).toHaveText([
    'src/components7 fichiers+14 −77 à lire',
    'src/pages2 fichiers+4 −22 à lire',
    'À la racine1 fichier+2 −11 à lire',
    'tests1 fichier+2 −11 à lire',
    'Écrits par un outil2 fichiers+2 −1ne se relisent pas',
  ]);
  await expect(count(page)).toHaveText('13 fichiers, dont 2 écrits par un outil, 11 à lire');
  await expect(rows(page), 'one folder is unfolded, with its first file').toHaveCount(7);
  await expect(code(page, 'src/components/a.ts')).toBeVisible();

  await page.keyboard.press('l');
  await expect(folders.first()).toHaveText('src/components7 fichiers+14 −76 à lire');
  await section(page).getByRole('button', { name: 'Marquer lus ces 6 fichiers' }).click();
  await expect(count(page)).toHaveText('13 fichiers, dont 2 écrits par un outil, 4 à lire');
  await expect(folders.first()).toHaveText('src/components7 fichiers+14 −7lu');
  await expect(rows(page), 'a folder that is read folds, the next one unfolds').toHaveText([/^about\.ts/, /^contact\.ts/]);
  await expect(code(page, 'src/pages/about.ts')).toBeFocused();
  await expect(section(page).getByRole('button', { name: /^Marquer lus ces/ }), 'two files are read one by one').toHaveCount(0);
  for (const left of [3, 2, 1]) {
    await page.keyboard.press('l');
    await expect(count(page)).toHaveText(`13 fichiers, dont 2 écrits par un outil, ${left} à lire`);
  }
  await expect(code(page, 'tests/home.spec.ts')).toBeFocused();
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('13 fichiers, tous lus sauf 2 écrits par un outil');
  await expect(rows(page)).toHaveCount(0);
  await expect(folders.nth(3), 'the last file is in there').toBeFocused();

  await folders.last().click();
  await rows(page).filter({ hasText: 'package-lock.json' }).locator('summary').click();
  await expect(code(page, 'package-lock.json')).toBeVisible();
  await expect(section(page).getByRole('button', { name: /^(Marquer|Remettre)/ })).toHaveCount(0);
});

test('A file that Fleet does not have whole says so, and leads to its place on GitHub', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = [
    changed('yarn.lock', { partial: true }),
    changed('src/rates.ts', { partial: true }),
    changed('img/logo.png', { status: 'added', partial: true, patch: null }),
    changed('src/data.bin', { partial: true, patch: null }),
    changed('src/moved.ts', { status: 'renamed', partial: true, patch: null }),
    changed('src/mode.sh', { patch: '' }),
  ];
  await start(page, 'three', pull);
  await expect(rows(page).locator('summary')).toHaveText([
    'src/rates.tsextraità lire',
    'img/logo.pngimageà lire',
    'src/data.binsans aperçuà lire',
    'src/moved.tsrenomméà lire',
    'src/mode.shsans aperçuà lire',
    'yarn.lockextraitécrit par un outil',
  ]);
  await expect(section(page)).toContainText('au moins +4 −2');
  await unfoldAll(page);
  const opened = await links(page);
  const there = (path: string) => 'https://github.com/atelier/portail/pull/241/files#diff-' + createHash('sha256').update(path).digest('hex');
  const paths = ['src/rates.ts', 'img/logo.png', 'src/data.bin', 'src/moved.ts', 'src/mode.sh', 'yarn.lock'];
  for (const [i, said] of [
    'Fleet n’a lu que le début de ce fichier. Lire la suite sur GitHub',
    'Une image, sans ligne à montrer. La comparer sur GitHub',
    'Fleet n’a pas reçu les lignes de ce fichier. Le lire sur GitHub',
    'Un fichier renommé, sans ligne à montrer. Le voir sur GitHub',
    'Fleet n’a pas reçu les lignes de ce fichier. Le lire sur GitHub',
    'Fleet n’a lu que le début de ce fichier. Lire la suite sur GitHub',
  ].entries()) {
    const row = rows(page).filter({ hasText: paths[i] });
    await expect(row.getByText(said)).toBeVisible();
    await row.getByRole('link', { name: new RegExp(paths[i] + '$') }).click();
  }
  expect(await opened()).toEqual(paths.map(there));
});

test('After the last file received the keyboard is on the way to the next ones, then on the first of them', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(21, 'day');
  await start(page, 'two', pull);
  await expect(count(page)).toHaveText('21 fichiers, 20 à lire sur les 20 premiers');
  const heading = section(page).getByRole('heading', { name: 'Changement' }).locator('..');
  await expect(heading, 'one is still to come').toContainText('au moins +40 −20');
  await expect(folder(page, 'src')).toContainText('20 fichiersau moins +40 −20');
  await enter(section(page).getByRole('button', { name: 'Marquer lus ces 20 fichiers' }));
  await expect(count(page)).toHaveText('21 fichiers, plus rien à lire sur les 20 premiers');
  await expect(more(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(count(page)).toHaveText('21 fichiers, 1 à lire');
  await expect(heading).toContainText('1 à lire+42 −21');
  await expect(rows(page).last().locator('summary')).toBeFocused();
  await expect(rows(page).last(), 'its folder unfolds over it').not.toBeInViewport();
  await page.keyboard.press('l');
  await expect(code(page, 'src/file-20.ts')).toBeInViewport({ ratio: 1 });
  await expect(count(page)).toHaveText('21 fichiers, 1 à lire');
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('21 fichiers, tous lus');
});

test('The keyboard goes on from the first of the next files that is still to read, or else from one that was read', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = [changed('README.md'), ...many(19, 'day'), changed('yarn.lock'), changed('a.ts'), changed('b.ts')];
  await start(page, 'two', pull);
  const row = (path: string) => fileList(page).locator(`[data-row="${path}"] > details > summary`);
  await enter(more(page));
  await expect(row('a.ts')).toBeFocused();
  for (const [path, next] of [['a.ts', 'b.ts'], ['b.ts', 'a.ts']]) {
    await row(path).click();
    await section(page).getByRole('button', { name: 'Marquer lu, ' + path }).click();
    await expect(readOnes(page).filter({ hasText: path })).toHaveCount(1);
    await page.reload();
    await enter(more(page));
    await expect(more(page)).toHaveCount(0);
    await expect(row(next)).toBeFocused();
  }
});

for (const [kind, last, row] of [
  ['a tool wrote', ['yarn.lock'], '//'],
  ['one reads, before a tool', ['yarn.lock', 'zoom.ts'], 'zoom.ts'],
] as const)
  test(`The keyboard goes on from the next files that ${kind}`, { tag: '@flow' }, async ({ page }) => {
    const pull = pulls();
    pull.first.files = [changed('README.md'), ...many(19, 'day'), ...last.map((path) => changed(path))];
    await start(page, 'two', pull);
    await enter(more(page));
    await expect(more(page)).toHaveCount(0);
    await expect(fileList(page).locator(`[data-row="${row}"] > details > summary`)).toBeFocused();
  });

test('L on the row of a folder leads to its first file to read', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = [...many(20, 'day'), changed('tests/a.ts')];
  await start(page, 'two', pull);
  await enter(more(page));
  await expect(folder(page, 'tests').locator('summary')).toBeFocused();
  await page.keyboard.press('l');
  await expect(code(page, 'tests/a.ts')).toBeFocused();
  await expect(count(page)).toHaveText('21 fichiers à lire');
  await page.keyboard.press('l');
  await expect(count(page)).toHaveText('21 fichiers, 20 à lire');
  await expect(folder(page, 'tests')).toHaveText(/lu$/);
});
