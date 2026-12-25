import { expect, test, type Page } from '@playwright/test';
import { afterWorkspaceResize, open, seedMessages } from './rig';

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

test('AC-3 · return recap starts collapsed and is acknowledged only on explicit Lu click', { tag: '@flow' }, async ({ page }) => {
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

test('AC-3 · four keys open the recap, read it and mark it as read', { tag: '@flow' }, async ({ page }) => {
  const { marks, confirm } = await start(page);
  await expect(block(page)).toContainText('Depuis ton retour');
  await page.keyboard.press('j');
  await expect(block(page).locator('summary')).toBeFocused();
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

test('AC-3 · the opened recap and its Lu stay in view when Tab follows Enter before the page is drawn', { tag: '@flow' }, async ({ page }) => {
  const { marks } = await start(page);
  await page.keyboard.press('j');
  await expect(block(page).locator('summary')).toBeFocused();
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
  await expect(range).toContainText('20 premiers faits sur 21 · jusqu’au');
  const through = (await range.locator('time').getAttribute('datetime'))!;
  const shown = await block(page)
    .locator('li[data-category] time')
    .evaluateAll((times) => times.map((t) => t.getAttribute('datetime')!).sort());
  expect(through).toBe(shown.at(-1));
  await expect(block(page).locator('[data-part=return-subject]')).toHaveCount(3);
  await expect(block(page).locator('li[data-category]')).toHaveCount(20);
  const subject = block(page).locator('[data-part=return-subject]', { hasText: 'portail-ci' });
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
  await page.keyboard.press('j');
  await expect(lu(page)).toBeFocused();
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
  await page.keyboard.press('j');
  await expect(lu(page)).toBeFocused();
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
  await start(
    page,
    (peer) => (peer.state.paged = false),
    (b) => {
      b.paused = true;
      b.needsYou.trust = { items: [{ project: 'api' }, { project: 'web' }, { project: 'docs' }], more: 0 };
    },
  );
  await expect(lu(page)).toBeDisabled();
  // The acknowledgement is the last row here: from the end, `k` starts at the one before.
  const rows = await page.evaluate(() => {
    const rows = [...document.querySelectorAll<HTMLElement>('main [data-item]')].filter(
      (el) => el.getClientRects().length && !el.matches('details:not([open]) details > summary'),
    );
    return { total: rows.length, disabled: rows.findIndex((el) => el.matches(':disabled')) };
  });
  expect(rows.disabled).toBe(rows.total - 1);
  const reached = new Set<number>();
  for (let i = 1; i < rows.total; i++) {
    await page.keyboard.press('k');
    reached.add(await page.evaluate(() =>
      [...document.querySelectorAll('main [data-item]')].indexOf(document.activeElement!)));
  }
  expect(reached).not.toContain(-1);
  expect(reached.size).toBe(rows.total - 1);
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
  for (const key of ['k', 'j']) {
    await page.keyboard.press(key);
    await expect(page.getByRole('main')).toBeFocused();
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
  await expect(first).toContainText('portail-ci', { timeout: 1500 });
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
