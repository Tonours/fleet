import { expect, test, type Locator, type Page } from '@playwright/test';
import { beside, day, list, morning, name, night, now, search } from './beside';
import { afterWorkspaceResize, faint, filled, headline, open, poll, request, seedMessages, shapes, tinted, unmarked } from './rig';

const block = (page: Page) => page.locator('[data-part=return]');
const lu = (page: Page) => block(page).getByRole('button', { name: 'Lu', exact: true });
const read = (page: Page) => block(page).getByText('Marqué comme lu');

type Prepare = NonNullable<NonNullable<Parameters<typeof open>[4]>['prepare']>;

/** Open Fleet with return recap, holding mark acknowledgements until `confirm`. */
async function start(page: Page, prepare?: Prepare, adjust?: Parameters<typeof open>[1]) {
  const rig = await open(page, adjust, true, false, { prepare });
  await expect(block(page)).toBeVisible();
  const marks: unknown[] = [];
  let confirm!: () => void;
  const gate = new Promise<void>((done) => (confirm = done));
  const original = rig.chat.handle;
  rig.chat.handle = ((q: Parameters<typeof original>[0]) => {
    if (!q.read?.mark) return original(q);
    marks.push(q.read);
    return gate.then(() => (rig.options.failPage ? 'timeout' : original(q)));
  }) as unknown as typeof original;
  return { ...rig, marks, confirm };
}

/** J goes from name to name, those of the request first, until this one. */
const reach = (page: Page, name: Locator) =>
  expect(async () => {
    await page.keyboard.press('j');
    await expect(name).toBeFocused({ timeout: 100 });
  }).toPass();

test('AC-3 · with an older daemon the return recap starts collapsed and is acknowledged only on explicit Lu click', { tag: '@flow' }, async ({ page }) => {
  const { marks, confirm, chat } = await start(page);
  // Collapsed by default inside Fleet home.
  await expect(block(page).locator('details')).not.toHaveAttribute('open', '');
  await expect(block(page)).toContainText('Depuis ton retour');

  // Typing in Chief chat and scrolling never silently acknowledges the return recap.
  const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
  await composer.fill('Point rapide');
  await page.mouse.move(450, 400);
  await page.mouse.wheel(0, 200);
  await page.waitForTimeout(150);
  expect(marks).toHaveLength(0);
  expect(chat.reads.get('feed')).toBe(1153);

  // Expanding reveals the summary details.
  await block(page).locator('summary').click();
  await expect(block(page).locator('details')).toHaveAttribute('open', '');
  expect(marks).toHaveLength(0);

  // Explicit click on `Lu` marks wire space `feed` as read.
  await lu(page).click();
  await expect.poll(() => marks.length).toBe(1);
  expect(marks[0]).toMatchObject({ space: 'feed', mark: true });
  confirm();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(chat.reads.get('feed')).toBe(1200);
});

test('AC-3 · the keyboard alone opens the recap, reads it and marks it as read', { tag: '@flow' }, async ({ page }) => {
  const { marks, confirm } = await start(page);
  await expect(block(page)).toContainText('Depuis ton retour');
  await reach(page, block(page).locator('summary'));
  await page.keyboard.press('Enter');
  await expect(block(page).locator('details')).toHaveAttribute('open', '');
  await page.keyboard.press('Tab');
  await expect(lu(page)).toBeFocused();
  expect(marks).toHaveLength(0);
  await page.keyboard.press('Enter');
  await expect.poll(() => marks.length).toBe(1);
  confirm();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
});

for (const on of ['the recap', 'Lu'])
  test(`AC-3 · → on ${on} goes to the next column, and marks nothing`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1512, height: 944 });
    /** Without facts to unfold, J stops on Lu. */
    const { marks } = await start(page, (chat) => void (chat.state.paged = on !== 'Lu'));
    await reach(page, on === 'Lu' ? lu(page) : block(page).locator('summary'));
    await page.keyboard.press('ArrowRight');
    await expect(name(page)).toBeFocused();
    await expect(block(page).locator('details[open]')).toHaveCount(0);
    expect(marks).toHaveLength(0);
  });

test('AC-3 · the opened recap and its Lu stay in view when Tab follows Enter before the page is drawn', { tag: '@flow' }, async ({ page }) => {
  const { marks } = await start(page);
  await reach(page, block(page).locator('summary'));
  /** Both keys in one frame: the page is told how much it grew with the focus already out of what grew. */
  await block(page).evaluate((el) => {
    el.querySelector('summary')!.click();
    el.querySelector<HTMLElement>('[data-action=read]')!.focus();
  });
  await afterWorkspaceResize(page);
  for (const part of [block(page).locator('summary'), lu(page)]) await expect(part).toBeInViewport({ ratio: 1 });
  await page.keyboard.press('Enter');
  await expect.poll(() => marks.length).toBe(1);
});

test('AC-3 · a failed acknowledgement leaves Lu recoverable, and leaving clears the read banner', { tag: '@flow' }, async ({ page }) => {
  const { marks, confirm, chat, options } = await start(page);
  options.failPage = true;
  confirm();
  await lu(page).click();
  const error = page.locator('[data-part=return-error]');
  await expect(error).toContainText('Reprise à vérifier');
  await expect(page.getByRole('button', { name: 'Lu', exact: true })).toHaveCount(0);
  expect(chat.reads.get('feed')).toBe(1153);

  options.failPage = false;
  await error.getByRole('button', { name: 'Recharger' }).click();
  await expect(lu(page)).toBeVisible();
  await lu(page).click();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(marks).toHaveLength(2);

  // Leaving Fleet and coming back removes the already-read summary.
  await page.keyboard.press('p');
  await page.keyboard.press('1');
  await expect(block(page)).toHaveCount(0);
});

test('AC-3 · a late refusal removes the recap without acknowledging', { tag: '@flow' }, async ({ page }) => {
  const { confirm, chat, marks } = await start(page);
  await lu(page).click();
  await expect.poll(() => marks.length).toBe(1);
  chat.state.refuse = true;
  confirm();
  await expect(page.locator('[data-part=return], [data-part=return-error]')).toHaveCount(0);
  expect(chat.reads.get('feed')).toBe(1153);
});

test('G6 · Lu and Marqué comme lu share one cell without shifting height', { tag: '@flow' }, async ({ page }) => {
  const { confirm } = await start(page);
  const measure = () =>
    block(page).evaluate((el) => {
      const [before, after] = [...el.querySelector('[data-action=read]')!.parentElement!.children].map((x) =>
        x.getBoundingClientRect(),
      );
      return {
        shared:
          Math.abs(before.right - after.right) <= 1 &&
          Math.abs(before.top + before.bottom - after.top - after.bottom) <= 2,
        height: el.getBoundingClientRect().height,
      };
    });
  const before = await measure();
  expect(before.shared).toBe(true);
  await lu(page).click();
  confirm();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  const after = await measure();
  expect(Math.abs(after.height - before.height)).toBeLessThanOrEqual(1);
});

type Mark = { from?: number; through?: { epoch: string; seq: number; witness: string | null } };

/** Open Fleet on a recap of 21 facts, recording every mark without holding it. */
async function paged(page: Page, prepare?: Prepare) {
  let snapshots = 0;
  const rig = await open(page, () => { snapshots++; }, true, false, {
    prepare: (chat) => {
      chat.reads.set('feed', 1095);
      prepare?.(chat);
    },
  });
  const marks: Mark[] = [];
  const original = rig.chat.handle;
  rig.chat.handle = ((q: Parameters<typeof original>[0]) => {
    if (q.read?.mark) marks.push(structuredClone(q.read));
    return original(q);
  }) as unknown as typeof original;
  await expect(block(page)).toBeVisible();
  return { ...rig, marks, snapshots: () => snapshots };
}

const repaired = /réglé|réparé|corrigé|vérifié par Fleet/i;

test('G1 · a 21st fact keeps Lu to the opened page, then the rest is read again', { tag: '@flow' }, async ({ page }) => {
  const { marks, chat } = await paged(page);
  await expect(block(page).locator('summary')).toContainText('Depuis ton retour · 3 échecs enregistrés · 3 relances acceptées, résultat non vérifié · 14 autres faits');
  await expect(lu(page)).toBeDisabled();
  await expect(block(page)).toContainText('Ouvre le détail pour valider ces 20 faits.');
  await lu(page).click({ force: true });
  expect(marks).toHaveLength(0);

  await block(page).locator('summary').click();
  const range = block(page).locator('[data-part=return-range]');
  await expect(range).toContainText(/^20 premiers faits sur 21 · jusqu’à \d\d:\d\d\. /);
  const through = (await range.locator('time').getAttribute('datetime'))!;
  const shown = await block(page)
    .locator('li[data-category] time')
    .evaluateAll((times) => times.map((t) => t.getAttribute('datetime')!).sort());
  expect(through).toBe(shown.at(-1));
  await expect(block(page).locator('[data-part=return-subject]')).toHaveCount(3);
  await expect(block(page).locator('li[data-category]')).toHaveCount(20);
  const subject = block(page).locator('[data-part=return-subject]', { hasText: 'Portail ci' });
  await expect(subject.locator('li[data-category=relaunch]').first()).toContainText('Relance acceptée, résultat non vérifié');
  await expect(subject.locator('li[data-category=failure]').first()).toContainText('Échec enregistré');
  await expect(block(page).getByText('Ce relevé ne précise ni qui reprend la main ni quand vérifier la suite.')).toHaveCount(1);
  await expect(block(page)).not.toContainText(repaired);

  await expect(lu(page)).toBeEnabled();
  await lu(page).click();
  await expect.poll(() => marks.length).toBe(1);
  expect(marks[0]).toMatchObject({ from: 1095, through: { epoch: 'demo', seq: 1195, witness: 'demo1195' } });
  expect(chat.reads.get('feed')).toBe(1195);

  await expect(block(page)).toContainText('Depuis ton retour · 1 relance acceptée, résultat non vérifié');
  await expect(range).toHaveCount(0);
  await expect(lu(page)).toBeEnabled();
  await lu(page).click();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(marks).toHaveLength(2);
  expect(marks[1]).toMatchObject({ from: 1195, through: { epoch: 'demo', seq: 1200, witness: 'demo1200' } });
  expect(chat.reads.get('feed')).toBe(1200);
  expect(chat.archive.map((a) => a.text).join(' ')).not.toMatch(repaired);
});

test('G1 · a lost acknowledgement is read again, never widened', { tag: '@flow' }, async ({ page }) => {
  const { marks, chat } = await paged(page, (peer) => (peer.state.loseAck = true));
  await block(page).locator('summary').click();
  await lu(page).click();
  const error = page.locator('[data-part=return-error]');
  await expect(error).toContainText('Reprise à vérifier');
  expect(chat.reads.get('feed')).toBe(1195);

  await error.getByRole('button', { name: 'Recharger' }).click();
  await expect(block(page)).toContainText('Depuis ton retour · 1 relance acceptée, résultat non vérifié');
  await lu(page).click();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(marks.map((m) => [m.from, m.through?.seq])).toEqual([
    [1095, 1195],
    [1195, 1200],
  ]);
  expect(chat.reads.get('feed')).toBe(1200);
});

test('G1 · an older daemon keeps one plain line and acknowledges the whole interval', { tag: '@flow' }, async ({ page }) => {
  const { marks, confirm, chat } = await start(page, (peer) => (peer.state.paged = false));
  await expect(block(page)).toContainText('Depuis ton retour · 47 nouvelles de mission.');
  await expect(block(page).locator('details, summary')).toHaveCount(0);
  await reach(page, lu(page));
  await lu(page).click();
  await expect.poll(() => marks.length).toBe(1);
  expect(marks[0]).not.toHaveProperty('through');
  expect(marks[0]).toMatchObject({ from: 1153, mark: true });
  confirm();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(chat.reads.get('feed')).toBe(1200);
});

test('G1 · Lu scrolled out of view is shown again before Enter acknowledges', { tag: '@flow' }, async ({ page }) => {
  const { marks } = await start(page, (peer) => {
    peer.state.paged = false;
    seedMessages(peer, 9);
  });
  await reach(page, lu(page));
  await page.getByRole('main').evaluate((el) => {
    el.scrollTop = el.scrollTop > 200 ? 0 : el.scrollHeight;
  });
  await expect(lu(page)).not.toBeInViewport();
  await page.keyboard.press('Enter');
  await expect(lu(page)).toBeInViewport();
  expect(marks).toHaveLength(0);
  await page.keyboard.press('Enter');
  await expect.poll(() => marks.length).toBe(1);
});

test('G1 · Lu of the opened recap is shown again before Enter acknowledges', { tag: '@flow' }, async ({ page }) => {
  const { marks } = await start(page, (peer) => seedMessages(peer, 24));
  await block(page).locator('summary').click();
  await expect(lu(page)).toBeEnabled();
  await lu(page).focus();
  await expect(lu(page)).not.toHaveAttribute('data-item');
  await page.getByRole('main').evaluate((el) => {
    el.scrollTop = el.scrollTop > 200 ? 0 : el.scrollHeight;
  });
  await expect(lu(page)).not.toBeInViewport();
  await page.keyboard.press('Enter');
  await expect(lu(page)).toBeInViewport();
  expect(marks).toHaveLength(0);
});

test('G1 · in pause, j and k pass the acknowledgement that cannot be given', { tag: '@flow' }, async ({ page }) => {
  /** The whole recap shows between the question and the last message. */
  await page.setViewportSize({ width: 1512, height: 944 });
  const { chat } = await day(page, {
    ...morning(),
    adjust: (board) => void (board.paused = true),
    prepare: (chat) => void (chat.state.paged = false),
  });
  await expect(lu(page)).toBeDisabled();
  /** What comes since the window opened is under the recap. */
  seedMessages(chat, 1);
  chat.turns.at(-1)!.reply = 'Je relance `export-csv`.';
  await poll(page);
  const names = page.getByRole('main').locator('[data-part=door], [data-item], [data-part=thread-link]').filter({ visible: true });
  await expect(names).toHaveText(['Reparer la ci', 'Lu', 'export-csv']);
  await names.first().focus();
  await page.keyboard.press('j');
  await expect(names.last()).toBeFocused();
  await page.keyboard.press('k');
  await expect(names.first()).toBeFocused();
});

test('G1 · once read, the hidden acknowledgement is no longer a stop for j and k', { tag: '@flow' }, async ({ page }) => {
  await start(
    page,
    (peer) => {
      peer.state.paged = false;
      const original = peer.handle;
      peer.handle = ((q: Parameters<typeof original>[0]) => {
        const reply = original(q);
        return q.read ? Object.assign({}, reply, { archive: [] }) : reply;
      }) as typeof original;
    },
    (b) => (b.needsYou.trust = { items: [{ project: 'api' }, { project: 'web' }], more: 0 }),
  ).then((rig) => rig.confirm());
  await lu(page).click();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  await page.getByRole('main').focus();
  for (const key of ['k', 'j', 'j', 'j', 'j', 'k', 'k', 'k', 'k']) {
    await page.keyboard.press(key);
    expect(await block(page).evaluate((el) => el.contains(document.activeElement))).toBe(false);
  }
});

test('G1 · archived repair wording from an older daemon reads as unverified', { tag: '@flow' }, async ({ page }) => {
  await start(page, (peer) => {
    peer.state.paged = false;
    peer.archive.push({ at: Date.now() - 3_600_000, text: 'Depuis ta dernière lecture, 2 soucis réglés par Fleet · 1 nouvelle de mission.' });
  });
  await block(page).locator('summary').click();
  const recaps = block(page).locator('[data-part=recaps]');
  await expect(recaps).toContainText('2 actions de Fleet, résultat non vérifié · 1 nouvelle de mission.');
  await expect(block(page)).not.toContainText(repaired);
});

test('G1 · a page outside the requested interval fails closed', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, false, {
    prepare: (peer) => {
      const original = peer.handle;
      peer.handle = ((q: Parameters<typeof original>[0]) => {
        const reply = original(q) as { page?: { through: { seq: number } } };
        if (q.read && reply.page) reply.page.through = { ...reply.page.through, seq: 1300 };
        return reply;
      }) as typeof original;
    },
  });
  await expect(page.locator('[data-part=return-error]')).toContainText('Reprise à vérifier');
  await expect(page.getByRole('button', { name: 'Lu', exact: true })).toHaveCount(0);
});

for (const mode of ['missing page', 'wrong witness', 'wrong start'] as const) {
  test(`G1 · a mark with ${mode} requires a fresh read without a second write`, { tag: '@flow' }, async ({ page }) => {
    const { marks } = await paged(page, (peer) => {
      const original = peer.handle;
      peer.handle = ((q: Parameters<typeof original>[0]) => {
        const reply = original(q) as { from: number; page?: { through: { witness: string } } };
        if (q.read?.mark && reply.page) {
          if (mode === 'missing page') delete reply.page;
          else if (mode === 'wrong witness') reply.page.through.witness = 'other';
          if (mode === 'wrong start') reply.from++;
        }
        return reply;
      }) as typeof original;
    });
    await block(page).locator('summary').click();
    await lu(page).click();
    const error = page.locator('[data-part=return-error]');
    await expect(error).toContainText('Reprise à vérifier');
    await error.getByRole('button', { name: 'Recharger' }).click();
    await expect(block(page)).toContainText('Depuis ton retour · 1 relance acceptée, résultat non vérifié');
    expect(marks).toHaveLength(1);
  });
}

test('I1 · failures lead the page without reordering the facts of a subject', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await paged(page);
  await block(page).locator('summary').click();
  const first = block(page).locator('[data-part=return-subject]').first();
  await expect(first).toContainText('Portail ci', { timeout: 1500 });
  await expect(first.locator('[data-category=failure]').last()).toBeInViewport({ ratio: 1 });
  const dates = await first.locator('time').evaluateAll((times) => times.map((t) => t.getAttribute('datetime')));
  expect(dates).toEqual([...dates].sort());
});

for (const moved of [false, true]) {
  test(`I1 · Lu keeps a visible reading focus after acknowledgement, moved=${moved}`, { tag: '@flow' }, async ({ page }) => {
    const { confirm, marks } = await start(page);
    const input = page.getByRole('textbox', { name: 'Message à Fleet' });
    await lu(page).press('Enter');
    await expect.poll(() => marks.length).toBe(1);
    if (moved) await input.focus();
    confirm();
    await expect(read(page)).toBeVisible();
    if (moved) await expect(input).toBeFocused();
    else await expect(block(page).locator('summary')).toBeFocused({ timeout: 1500 });
  });
}

for (const lost of [false, true]) {
  test(`T2 · returning to an unchanged window still loads page two, lost=${lost}`, { tag: '@flow' }, async ({ page }) => {
    const { marks, snapshots } = await paged(page, (peer) => (peer.state.loseAck = lost));
    const before = snapshots();
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await expect.poll(snapshots, { timeout: 2000 }).toBe(before + 1);
    await block(page).locator('summary').click();
    await lu(page).click();
    if (lost) await page.locator('[data-part=return-error]').getByRole('button', { name: 'Recharger' }).click();
    await expect(block(page)).toContainText('Depuis ton retour · 1 relance acceptée, résultat non vérifié');
    expect(marks.map((mark) => mark.through?.seq)).toEqual([1195]);
  });
}

type Decided = NonNullable<Parameters<Prepare>[0]['state']['decided']>;

/** `n` questions the Chief answered, one a minute from yesterday 21:00. */
const decided = (n: number, edit: Partial<Decided['items'][number]>[] = [], proposals = 0): Decided => ({
  proposals,
  items: Array.from({ length: n }, (_, i) => ({
    id: `q${i + 1}`,
    at: new Date(new Date().setHours(-3, i, 0, 0)).toISOString(),
    by: 'chief',
    thread: null,
    asker: 'export-csv',
    question: `Question ${i + 1} ?`,
    answer: `Réponse ${i + 1}.`,
    why: null,
    ...edit[i],
  })),
});
const sentence = (page: Page) => page.locator('[data-part=decided]');
const decisions = (page: Page) => page.getByRole('complementary', { name: 'Tranché pour toi' });

test('AC-3 · the decisions made for the owner open from their number, five at a time', { tag: '@flow' }, async ({ page }) => {
  await start(page, (peer) => {
    peer.state.decided = decided(
      11,
      [
        { why: 'Les tableurs français l’ouvrent.' },
        { by: 'coordinator', asker: 'prd-1234-export-csv' },
        { by: 'specialist', asker: null },
      ],
      4,
    );
  });
  await expect(sentence(page)).toHaveText('J’ai tranché onze questions pour toi.');
  const door = sentence(page).getByRole('button', { name: 'onze questions' });
  await door.focus();
  await page.keyboard.press('Enter');
  const items = decisions(page).getByRole('listitem');
  await expect(items).toHaveCount(5);
  await expect(items.nth(0).locator('p')).toHaveText([
    'Question 1 ?',
    'Réponse 1.',
    'Les tableurs français l’ouvrent.',
    /^Export csv, .*21:00\. Revenir dessus$/,
  ]);
  await expect(items.nth(1).locator('p').last()).toHaveText(/^Export csv, .*21:01\. Son coordinateur a répondu\. Revenir dessus$/);
  await expect(items.nth(1).getByText('Export csv', { exact: true })).toHaveAttribute('title', 'Export csv · PRD-1234');
  await expect(items.nth(2).locator('p').last()).toHaveText(/^On demandait, .*21:02\. Un spécialiste a répondu\.$/);
  await expect(decisions(page).locator('[data-part=decided-page] > div > p')).toHaveText('J’ai aussi trié quatre propositions.');

  await decisions(page).getByRole('button', { name: 'Voir les cinq suivantes' }).press('Enter');
  await expect(items).toHaveCount(10);
  await expect(items.nth(5)).toBeFocused();
  await decisions(page).getByRole('button', { name: 'Voir l’autre' }).press('Enter');
  await expect(items).toHaveCount(11);
  await expect(items.nth(10)).toBeFocused();
  const buttons = decisions(page).getByRole('button');
  await expect(buttons).toHaveText(['', ...Array(10).fill('Revenir dessus')]);
  await expect(buttons.first()).toHaveAccessibleName('Fermer Tranché pour toi');

  await page.keyboard.press('Escape');
  await expect(decisions(page)).toHaveCount(0);
  await expect(door).toBeFocused();
});

for (const colorScheme of ['light', 'dark'] as const)
  test(`AC-3 · the page of decisions keeps the shapes of the app, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await start(page, (peer) => {
      const long = 'Un mot, puis unTrèsLongIdentifiantQuiNeSeCoupeNullePart'.repeat(4);
      peer.state.decided = decided(7, [{ question: long, answer: long, why: long, asker: 'a'.repeat(80) }], 4);
    });
    await sentence(page).getByRole('button').click();
    await expect(decisions(page).getByRole('listitem')).toHaveCount(5);
    for (const width of [390, 1512, 2560]) {
      await page.setViewportSize({ width, height: 844 });
      expect(await faint(page, 'texts'), `${width}`).toEqual([]);
      expect(await shapes(page), `${width}`).toEqual([]);
      expect(await tinted(page), `${width}`).toEqual([]);
      expect(await unmarked(page), `${width}`).toEqual([]);
      /** The question beside it can have one. */
      expect((await filled(page)).length, `${width}`).toBeLessThanOrEqual(width < 1200 ? 0 : 1);
      await expect(decisions(page).locator('[data-variant=default]')).toHaveCount(0);
      const wide = await decisions(page).evaluate((el) =>
        [el, ...el.querySelectorAll('*')].filter((x) => x.scrollWidth > x.clientWidth + 1 && x.clientWidth).map((x) => x.tagName),
      );
      expect(wide, `${width}`).toEqual([]);
    }
  });

for (const [width, height] of [[390, 844], [1512, 944], [2560, 1440]])
  test(`AC-3 · the page of decisions has the column of the lists, or the place of the conversation, and closes alone, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await page.setViewportSize({ width, height });
    await day(page, { ...morning(), prepare: (chat) => void (chat.state.decided = decided(7)) });
    const columns = width >= 1200;
    const three = width >= 2200;
    if (columns) {
      await page.keyboard.press('Control+k');
      await page.getByRole('searchbox').fill(search.agent);
      await expect(page.getByRole('option')).toHaveCount(1);
      await page.keyboard.press('Enter');
      await expect(name(page)).toContainText(search.agent);
    }
    const field = page.getByRole('textbox', { name: 'Message à Fleet' });
    await request(page).getByRole('radio').first().check();
    await field.fill('Un brouillon.');
    await expect(list(page).locator('[data-part=decided]')).toHaveCount(three ? 1 : 0);
    const door = sentence(page).getByRole('button', { name: 'sept questions' });
    const box = await (three ? list(page) : columns ? beside(page) : page.getByRole('main')).boundingBox();
    await door.press('Enter');
    await expect(decisions(page).getByRole('heading', { level: 2 })).toBeFocused();
    await expect.poll(() => decisions(page).boundingBox()).toEqual(box);
    if (three) await expect(name(page), 'what is read stays').toContainText(search.agent);
    await page.keyboard.press('Escape');
    await expect(decisions(page)).toHaveCount(0);
    await expect(door).toBeFocused();
    await expect(request(page).getByRole('radio').first()).toBeChecked();
    await expect(field).toHaveValue('Un brouillon.');
    if (!columns) return;
    await expect(name(page)).toContainText(search.agent);
    await page.keyboard.press('Escape');
    await expect(name(page)).not.toContainText(search.agent);
  });

test('AC-3 · the page of decisions keeps what it shows and its focus when the window changes size', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.setViewportSize({ width: 2560, height: 1440 });
  await day(page, { ...morning(), prepare: (chat) => void (chat.state.decided = decided(12)) });
  await list(page).getByRole('button', { name: 'douze questions' }).press('Enter');
  await decisions(page).getByRole('button', { name: 'Voir les cinq suivantes' }).press('Enter');
  const items = decisions(page).getByRole('listitem');
  for (const width of [1512, 390, 2560, 1512]) {
    await page.setViewportSize({ width, height: 944 });
    await expect(list(page).locator('[data-part=decided]')).toHaveCount(width >= 2200 ? 1 : 0);
    await expect(items).toHaveCount(10);
    await expect(items.nth(5)).toBeFocused();
  }
  await page.keyboard.press('Escape');
  await expect(decisions(page)).toHaveCount(0);
  await expect(sentence(page).getByRole('button', { name: 'douze questions' })).toBeFocused();
});

test('AC-3 · a sentence agrees with its count, and says when only proposals were sorted', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, (peer) => (peer.state.decided = decided(1)));
  await expect(sentence(page)).toHaveText('J’ai tranché une question pour toi.');
  for (const [list, words] of [
    [decided(7), 'J’ai tranché sept questions pour toi.'],
    [decided(17), 'J’ai tranché 17 questions pour toi.'],
    [decided(0, [], 1), 'J’ai trié une proposition pour toi.'],
    [decided(0, [], 4), 'J’ai trié quatre propositions pour toi.'],
  ] as const) {
    chat.state.decided = list;
    await page.reload();
    await expect(sentence(page)).toHaveText(words);
  }
  await expect(sentence(page).getByRole('button'), 'the sentence says it all').toHaveCount(0);
  chat.state.decided = decided(7);
  await page.reload();
  await sentence(page).getByRole('button').click();
  await expect(decisions(page).getByRole('button', { name: 'Voir les deux autres' })).toBeVisible();
});

test('AC-3 · the decisions stay as long as the card that tells them', { tag: '@flow' }, async ({ page }) => {
  const { confirm, chat } = await start(page, (peer) => (peer.state.decided = decided(2)));
  confirm();
  await lu(page).click();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  await expect(sentence(page)).toBeVisible();
  const comeBack = () => page.evaluate(() => window.dispatchEvent(new Event('focus')));
  const { handle } = chat;
  const reading = (answer: () => unknown) =>
    (chat.handle = ((q: Parameters<typeof handle>[0]) => (q.read ? answer() : handle(q))) as typeof handle);
  await sentence(page).getByRole('button').click();
  reading(() => 'timeout');
  await comeBack();
  await expect(page.locator('[data-part=return-error]')).toBeAttached();
  await expect(decisions(page).getByRole('listitem'), 'a reading that fails closes nothing').toHaveCount(2);
  await page.keyboard.press('Escape');
  chat.handle = handle;
  chat.state.decided = decided(0);
  await comeBack();
  await expect(page.locator('[data-part=return-error]')).toHaveCount(0);
  await expect(sentence(page), 'a reading that finds nothing new changes nothing').toHaveText('J’ai tranché deux questions pour toi.');
  await page.keyboard.press('p');
  reading(() => new Promise(() => {}));
  await page.keyboard.press('1');
  await expect(page.locator('[data-part=recaps-bar]')).toBeVisible();
  await expect(sentence(page), 'it left with its card, before the next reading').toHaveCount(0);
});

for (const [name, later, words] of [
  ['other decisions', decided(1, [{ id: 'new', question: 'Nouvelle ?' }]), ['J’ai tranché une question pour toi.']],
  ['no decision', decided(0), []],
  ['an older daemon', undefined, []],
] as const)
  test(`AC-3 · new facts and ${name} change nothing in the page the owner reads`, { tag: '@flow' }, async ({ page }) => {
    const { confirm, chat, state } = await start(page, (peer) => (peer.state.decided = decided(7, [], 4)));
    confirm();
    await lu(page).click();
    await expect(read(page)).toHaveCSS('visibility', 'visible');
    await sentence(page).getByRole('button').click();
    await decisions(page).getByRole('button', { name: 'Voir les deux autres' }).click();
    await expect(decisions(page).getByRole('listitem')).toHaveCount(7);
    const before = await decisions(page).innerText();
    state.latest = 1205;
    chat.state.decided = later;
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await expect(block(page)).toContainText('1 nouvelle de mission');
    expect(await decisions(page).innerText()).toBe(before);
    await expect(sentence(page), 'behind the page, the card tells the new ones').toHaveText(words);
  });

test('AC-3 · a decision has the name of its thread, else the one that it was signed with', { tag: '@flow' }, async ({ page }) => {
  await start(
    page,
    (peer) => (peer.state.decided = decided(3, [
      { thread: 't0', asker: null },
      // Two projects can have one slug: the thread finds its own pull request.
      { thread: 't1', asker: 'api-12-ci' },
      { thread: 'gone', asker: 'prd-9-tidy-the-menu' },
    ])),
    ({ desktop: { missions: [first, second, third] } }) => {
      first.members[0].slug = 'prd-8-export-csv';
      for (const [{ members: [member] }, title] of [[second, 'fix: retry the export'], [third, 'fix: close the menu']] as const)
        Object.assign(member, {
          slug: 'api-12-ci',
          pr: { number: 12, title, state: 'OPEN', url: `https://github.com/${member.project.toLowerCase()}/api/pull/12` },
        });
    },
  );
  await sentence(page).getByRole('button').click();
  const names = decisions(page).getByRole('listitem').locator('p:last-child');
  await expect(names).toHaveText([/^Export csv, /, /^Retry the export, /, /^Tidy the menu, /]);
  await expect(names.first().getByText('Export csv', { exact: true })).toHaveAttribute('title', 'Export csv · PRD-8');
});

test('AC-3 · the decisions of two agents of one name have their projects', { tag: '@flow' }, async ({ page }) => {
  await start(
    page,
    (peer) => (peer.state.decided = decided(2, [{ thread: 't0' }, { thread: 't1' }])),
    ({ desktop }) => {
      for (const { members: [member] } of desktop.missions.slice(0, 2)) member.slug = 'export-csv';
    },
  );
  await sentence(page).getByRole('button').click();
  const names = decisions(page).getByRole('listitem').locator('p:last-child');
  await expect(names).toHaveText([/^MCP\/export-csv, /, /^Navigation\/export-csv, /]);
});

test('AC-3 · a pull request and an agent that arrive rename nobody in the page the owner reads', { tag: '@flow' }, async ({ page }) => {
  let arrived = false;
  await start(
    page,
    (peer) => (peer.state.decided = decided(2, [{ asker: 'exports-12-ci' }])),
    ({ desktop, prs, needsYou }) => {
      if (!arrived) return;
      const [mission] = desktop.missions;
      const [pull] = prs!.groups![0].items;
      prs!.groups![0].items.push({ ...pull, repo: 'atelier/exports', number: 12, title: 'Exports par lot' });
      desktop.missions.push({ ...mission, id: 'later', members: [{ ...mission.members[0], id: 'later', slug: 'prd-1234-export-csv' }] });
      needsYou.questions.items.pop();
    },
  );
  const door = sentence(page).getByRole('button');
  const names = decisions(page).getByRole('listitem').locator('p:last-child');
  await door.click();
  await expect(names).toHaveText([/^Exports 12 ci, /, /^Export csv, /]);
  const waiting = await headline(page).innerText();
  arrived = true;
  await poll(page);
  await expect(headline(page)).not.toHaveText(waiting);
  await expect(names).toHaveText([/^Exports 12 ci, /, /^Export csv, /]);
  await page.keyboard.press('Escape');
  await door.click();
  // The agent that came has the same short name, « Export csv »: each one now shows its whole name.
  await expect(names, 'opened again').toHaveText([/^Exports par lot, /, /^export-csv, /]);
});

for (const [name, list] of [
  ['an older daemon', undefined],
  ['nothing decided', decided(0)],
  ['a malformed list', { proposals: 1, items: [{ ...decided(1).items[0], by: 'owner' }] } as unknown as Decided],
] as const)
  test(`AC-13 · ${name} leaves today’s card alone`, { tag: '@flow' }, async ({ page }) => {
    const { confirm } = await start(page, (peer) => (peer.state.decided = list));
    await expect(block(page)).toContainText('Depuis ton retour');
    await expect(sentence(page)).toHaveCount(0);
    confirm();
    await lu(page).click();
    await expect(read(page)).toHaveCSS('visibility', 'visible');
  });

test('On a phone held sideways the column of the Chief opens on the first line of its summary', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  await day(page, {
    ...night(),
    today: true,
    prepare(chat) {
      seedMessages(chat, 4);
    },
  });
  const summary = page.getByRole('main').locator('[data-part=return]').last();
  await expect(summary).toBeVisible();
  await expect.poll(async () => {
    const [box, main] = await Promise.all([summary.boundingBox(), page.getByRole('main').boundingBox()]);
    return !!box && !!main && box.y >= main.y - 1;
  }).toBe(true);
});
