import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { beside, cause, day, every, morning, name, now, portal, search, type Ask } from './beside';
import { changed, checks, many, pulls } from './pull';
import { faint, focusMark, headline, inSight, poll, request, seedMessages, shapes, tinted, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris' });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

const sizes = { one: { width: 390, height: 844 }, two: { width: 1512, height: 944 }, three: { width: 2560, height: 1440 } };

/** Iris is the subject at rest: her PR shows with nothing opened, except on one page. */
async function start(page: Page, size: keyof typeof sizes = 'two', pull = pulls(), asks: Ask[] = []) {
  await page.setViewportSize(sizes[size]);
  return { ...(await day(page, { ...pull, asks })), pull };
}
async function opens(page: Page, agent: string) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill(agent);
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText(agent);
}
const space = (page: Page, name: string) => page.getByRole('navigation').getByRole('button', { name, exact: true }).click();

const section = (page: Page) => beside(page).locator('[data-part=agent-pull]');
const rows = (page: Page) => section(page).getByRole('list', { name: 'Fichiers changés' }).getByRole('listitem');
const code = (page: Page, path: string) => section(page).getByRole('group', { name: 'Changements de ' + path });
const unfolded = (page: Page) =>
  section(page).locator('details').evaluateAll((all) => all.flatMap((el, i) => ((el as HTMLDetailsElement).open ? [i] : [])));
const more = (page: Page) => section(page).getByRole('button', { name: /^(Fichiers suivants|Lecture…)$/ });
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
  await section(page).getByRole('heading').click();
  await expect(words(page)).toBeFocused();
}

/** A reading that takes its time, until it is let go. */
function held(part = '') {
  let go!: () => void;
  const wait = new Promise<void>((done) => (go = done));
  return { answer: (asked: string) => (asked.startsWith(part) ? wait : undefined), go };
}

/** What AC-1 counts: the words of each column without the lines of code, and what can be pressed. */
async function calm(page: Page, clicks: number) {
  await page.addStyleTag({ content: 'pre { visibility: hidden }' });
  const seen = await inSight(page);
  expect(seen.clicks).toContain('Ouvrir la PR 241 sur GitHub');
  expect(seen.clicks.length, seen.clicks.join(' | ')).toBeLessThanOrEqual(clicks);
  for (const words of seen.columns) expect(words.split(' ').length, words).toBeLessThanOrEqual(125);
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
    await expect(section(page).getByRole('heading')).toHaveText('PR 241');
    await expect(section(page).getByText('CI en échec', { exact: true })).toBeVisible();
    await expect(section(page).locator('[data-part=dot]')).toHaveClass(/bg-destructive/);
    await expect(section(page).getByText('attendre la page')).toHaveText('Attendre la page avant de lire les prix', { useInnerText: true });
    await expect(section(page)).toContainText('Sept contrôles sur huit sont verts, « prix » est rouge.');
    expect(await unfolded(page)).toEqual(open);
    await expect(rows(page).nth(0).locator('summary')).toHaveText('rates.tssrc+2 −1');
    await expect(code(page, 'src/rates.ts')).toContainText('+more src/rates.ts');
    await expect(rows(page).nth(1).locator('summary')).toHaveText('pricing.tssrcextrait');
    await expect(section(page).getByText('La suite est sur GitHub.').filter({ visible: true })).toHaveCount(size === 'three' ? 1 : 0);
    await expect(rows(page).nth(3)).toHaveText('logo.pngimgsans aperçu');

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

for (const [width, height, clicks] of [[1280, 820, 34], [1512, 944, 34], [2560, 1440, 36]])
  test(`AC-1 · the usual morning stays calm at ${width} px with a PR beside`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await day(page, pulls({ ...morning(), prepare: (chat) => seedMessages(chat, 4) }));
    await expect(rows(page)).toHaveCount(3);
    const { columns, fields } = await calm(page, clicks);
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
    await expect(section(page).getByRole('heading')).toHaveText('PR 240');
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
  await expect(section(page).getByRole('heading')).toHaveText('PR 241');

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
  await expect(after).toHaveCount(40);
  await expect(rows(page)).toHaveCount(40);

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
  await expect(rows(page).filter({ hasText: 'more last' })).toHaveCount(40);
  await expect(rows(page)).toHaveCount(40);
  await expect(more(page)).toBeFocused();
});

test('Files asked for once the base moved come in the end, and a digit answers meanwhile', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(65, 'first');
  await start(page, 'two', pull, [cause]);
  const read = (words: string) => rows(page).filter({ hasText: 'more ' + words });
  await expect(read('first')).toHaveCount(20);
  const moves = (base: string, words: string) => {
    pull.calls.length = 0;
    pull.first.base = base.repeat(40);
    pull.first.files = many(65, words);
  };
  moves('d', 'second');
  const reading = held('detail');
  pull.state.answer = reading.answer;
  await more(page).press('Enter');
  await expect.poll(() => pull.parts()).toEqual(['files 2', 'detail']);
  await expect(read('first')).toHaveCount(20);
  await expect(section(page)).toContainText('« prix » est rouge.');
  await expect(section(page)).toContainText('20 fichiers sur 65');
  await expect(section(page).locator('button[data-waiting]')).toBeFocused();
  const chosen = await digit(page, 2);
  reading.go();
  await expect(read('second')).toHaveCount(40);
  await expect(rows(page)).toHaveCount(40);
  expect(pull.parts()).toEqual(['files 2', 'detail', 'files 1', 'files 2']);
  await expect(chosen, 'the owner is at the question').toBeFocused();

  moves('e', 'third');
  await more(page).press('Enter');
  await expect(read('third')).toHaveCount(60);
  await expect(rows(page).nth(40).locator('summary')).toBeFocused();

  moves('f', 'last');
  pull.state.answer = (part) => (part === 'detail' ? 'timeout' : undefined);
  await more(page).press('Enter');
  await expect(section(page)).toContainText('La lecture de cette PR a échoué.');
  await expect(read('third'), 'a reading that failed takes nothing').toHaveCount(60);
  await expect(more(page)).toBeFocused();
  await digit(page, 1);
  pull.state.answer = undefined;
  await section(page).getByRole('button', { name: 'Réessayer' }).press('Enter');
  await expect(read('last')).toHaveCount(65);
  await expect(rows(page)).toHaveCount(65);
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
  await read.press('Enter');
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
  await more(page).press('Enter');
  const again = ['detail', 'files 1', 'files 2'];
  await expect.poll(() => pull.parts()).toEqual(['files 2', ...again, ...again, 'detail']);
  await expect(more(page)).toHaveAttribute('aria-disabled', 'false');
  await expect(more(page)).toBeFocused();
  await expect(rows(page)).toHaveCount(20);
  pull.state.answer = undefined;
  await more(page).press('Enter');
  await expect(rows(page)).toHaveCount(40);
});

test('Files of a base that moved twice while they were read leave a way to the new ones', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(2, 'before');
  const { refresh } = await start(page, 'two', pull);
  await expect(code(page, 'src/file-0.ts')).toContainText('+more before');
  const moves = async (base: string) => {
    pull.calls.length = 0;
    pull.first.base = base.repeat(40);
    pull.first.files = many(2, base);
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
    await space(page, 'Mes PR');
    await expect(page.getByText(/GitHub lu le/)).toBeVisible();
  };
  for (const [red, fact, leave, back] of [
    ['espace', 'Draft', list, () => space(page, 'Fleet')],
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

  await section(page).getByRole('button', { name: 'Réessayer' }).press('Enter');
  await expect(name(page)).toBeFocused();
  await expect.poll(() => pull.parts()).toEqual(['detail', 'files 1', 'detail', 'files 1']);
  await expect(failed).toBeVisible();
  pull.state.answer = undefined;
  await space(page, 'Mes PR');
  await space(page, 'Fleet');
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
  await expect(section(page).getByRole('heading')).toHaveText('PR 240');
  await expect(section(page)).not.toContainText('Ouverture impossible');
});

test('Files past the first 20 are one press away, and the keyboard goes on from them', { tag: '@flow' }, async ({ page }) => {
  const pull = pulls();
  pull.first.files = many(21, 'day');
  await start(page, 'two', pull);
  await expect(rows(page)).toHaveCount(20);
  await expect(section(page)).toContainText('20 fichiers sur 21');
  await more(page).focus();
  await page.keyboard.press('Enter');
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
  await space(page, 'Mes PR');
  await opens(page, 'Iris');
  await expect(rows(page)).toHaveCount(3);
  for (const n of [0, 2]) await rows(page).nth(n).locator('summary').click();
  await expect.poll(() => unfolded(page)).toEqual([2]);
  await page.keyboard.press('Escape');
  await space(page, 'Fleet');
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
      if (size === 'one') {
        await opens(page, 'Iris');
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
