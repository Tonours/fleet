import { expect, test } from '@playwright/test';
import { open, reviewChoices } from './rig';

test(
  'Fil keeps project folds and selection when the list is hidden or refreshed',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const rig = await open(page, undefined, true, true);
    const list = page.getByRole('region', { name: 'Décisions par projet' });
    await expect(list.locator('[aria-expanded]')).toHaveCount(5);
    await expect(list.locator('[data-item]')).toHaveCount(8);
    await list.getByRole('button', { name: /MCP/ }).click();
    await expect(list.getByRole('button', { name: /MCP/ })).toHaveAttribute('aria-expanded', 'false');
    await list.getByRole('button', { name: /raccourcis/ }).click();
    const current = list.locator('[aria-current=true]');
    await expect(current).toContainText('raccourcis');
    await expect(page.getByRole('complementary', { name: 'Mission' })).toContainText('Agent 2');
    await page.getByRole('button', { name: 'Masquer la liste' }).click();
    await expect(list).toBeHidden();
    await expect(page.getByRole('button', { name: 'Afficher la liste' })).toBeFocused();
    await rig.refresh();
    await page.getByRole('button', { name: 'Afficher la liste' }).click();
    await expect(page.getByRole('button', { name: 'Masquer la liste' })).toBeFocused();
    await expect(current).toContainText('raccourcis');
    await expect(list.getByRole('button', { name: /MCP/ })).toHaveAttribute('aria-expanded', 'false');
    for (const [width, height, left, right] of [
      [1280, 800, 290, 268.8],
      [1440, 900, 316.8, 302.4],
      [1920, 1080, 380, 370],
    ]) {
      await page.setViewportSize({ width, height });
      expect((await list.boundingBox())!.width).toBeCloseTo(left, 1);
      expect((await page.getByRole('complementary', { name: 'Mission' }).boundingBox())!.width).toBeCloseTo(
        right,
        1,
      );
      expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
    }
  },
);

test(
  'Fil displays the actual question and keeps edits across projects without submitting',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const detail = page.locator('[data-part=decision-detail]');
    await expect(detail.getByRole('heading', { level: 1 })).toHaveText(
      'Sans droit d’export, on grise le bouton ?',
    );
    await expect(detail).toContainText('Deux agents attendent cette règle.');
    await expect(detail).toContainText('Contacts et Dossiers font déjà ce choix.');
    await detail.getByRole('radio', { name: /Griser/ }).check();
    await detail.getByRole('button', { name: 'Ajouter une précision' }).click();
    await detail.getByRole('textbox').fill('Même présentation');
    const list = page.getByRole('region', { name: 'Décisions par projet' });
    await list.getByRole('button', { name: /raccourcis/ }).click();
    await list.getByRole('button', { name: 'Exporter sans permission' }).click();
    await expect(detail.getByRole('radio', { name: /Griser/ })).toBeChecked();
    await expect(detail.getByRole('textbox')).toHaveValue('Même présentation');
    await detail.getByRole('button', { name: 'Continuer', exact: true }).click();
    await expect(detail.getByRole('heading', { level: 1 })).toHaveText('Comment expliquer la restriction ?');
    await expect(detail.getByRole('heading', { level: 1 })).toBeFocused();
    await detail.getByRole('button', { name: 'Retour' }).click();
    await expect(detail.getByRole('heading', { level: 1 })).toBeFocused();
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);

test(
  'Comparison uses option keys and enlarges without choosing or storing images',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1920, height: 1080 });
    const rig = await open(page, undefined, true, true, { compare: true });
    const detail = page.locator('[data-part=decision-detail]');
    const zoom = detail.getByRole('button', { name: /Agrandir.*Griser/ });
    const image = rig.chat.decisions.item.renders![1];
    await expect(zoom.locator('img')).toHaveAttribute('src', 'data:image/png;base64,' + image.png);
    await detail.getByText('Comparer les options').click();
    await expect(detail.getByText(/reste visible, mais indisponible/)).toBeVisible();
    await zoom.click();
    const dialog = page.getByRole('dialog', { name: /Griser/ });
    await expect(dialog.getByRole('img')).toBeVisible();
    await expect(dialog.getByRole('img')).toBeInViewport({ ratio: 1 });
    await page.keyboard.press('Escape');
    await expect(zoom).toBeFocused();
    await expect(detail.getByRole('radio', { checked: true })).toHaveCount(0);
    await detail.getByRole('radio', { name: /Griser/ }).check();
    const saved = await page.evaluate(() => JSON.stringify(localStorage));
    expect(saved).toContain(image.digest);
    expect(saved).not.toContain(image.png);
    expect(rig.chat.decisions.calls).toEqual([]);
    rig.chat.decisions.flags.change = 'replace';
    await rig.refresh();
    await expect(zoom).toHaveCount(0);
  },
);

test(
  'After confirmation a documented deadline beats a second choice on the same project',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        const more = b.needsYou.questions.items.find((q) => q.id === 'q5')!;
        more.actionable = true;
        const urgent = b.needsYou.questions.items.find((q) => q.id === 'q2')!;
        urgent.actionable = true;
        if (!b.needsYou.questions.items.some((q) => q.id === 'group')) {
          urgent.priority = 0;
          urgent.priorityReason = 'deadline';
          urgent.deadline = Date.parse(b.at) + 60_000;
        }
      },
      true,
      true,
    );
    rig.chat.decisions.flags.deadline = Date.now() + 60_000;
    const dialog = await reviewChoices(page);
    await dialog.getByText('Envoyer les 3 réponses').click();
    await expect(dialog.getByText(/Zendesk.*échéance/)).toBeVisible();
    await dialog.getByText('Fermer').click();
    await expect(page.locator('[data-part=projects] [aria-current]')).toContainText('livraisons');
    await expect(page.locator('[data-part=decision-detail] time[datetime]').first()).toHaveAttribute(
      'datetime', new Date(rig.chat.decisions.flags.deadline).toISOString(),
    );
    expect(rig.chat.decisions.calls).toHaveLength(1);
  },
);

test(
  'A deferred review keeps the answers visible and one way back to review',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const dialog = await reviewChoices(page);
    await dialog.getByText('Plus tard').click();
    const detail = page.locator('[data-part=inline-decision]');
    await expect(detail).toContainText('Même présentation');
    await expect(detail).toContainText('Infobulle');
    await expect(detail).toContainText('Contacts');
    await detail.getByRole('button', { name: 'Reprendre la relecture' }).click();
    await expect(dialog.getByText('Relis tes réponses')).toBeVisible();
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);

test(
  'An outage keeps the focused draft editable without dispatching shortcuts',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const detail = page.locator('[data-part=inline-decision]');
    await detail.getByRole('radio', { name: /Griser/ }).check();
    await detail.getByRole('button', { name: 'Ajouter une précision' }).click();
    const field = detail.getByRole('textbox');
    await field.fill('Test ');
    rig.state.offline = true;
    await expect(page.locator('[data-part=status]')).toContainText('Nouvel essai', { timeout: 8000 });
    await expect(field).toBeFocused();
    await page.keyboard.type('p3');
    await expect(field).toHaveValue('Test p3');
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);

test('Fil pairs the local deadline with the work it unblocks', { tag: '@flow' }, async ({ page }) => {
  const now = new Date(2026, 11, 12, 9, 12).getTime();
  const due = now + 45 * 60_000;
  await open(page, undefined, true, true, { now, due });
  const facts = page.locator('[data-part=decision-context]');
  await expect(facts).toContainText('Interface et API');
  await expect(facts).toContainText('livrer la démo');
  const time = page.locator('[data-part=inline-decision] time');
  await expect(time).toHaveAttribute('datetime', new Date(due).toISOString());
  await expect(time).toBeInViewport({ ratio: 1 });
  await expect(time).toHaveCSS('font-size', '17px');
  await expect(facts.locator('svg')).toHaveCount(1);
  await expect(page.locator('[data-part=inline-decision] h1')).toBeVisible();
  expect((await time.boundingBox())!.y).toBeLessThan((await page.locator('[data-part=inline-decision] h1').boundingBox())!.y);
  await expect(page.locator('[data-part=priority] [data-tone=attention]')).toHaveCount(1);
});

for (const offset of [-1, 0, 1440, undefined]) {
  test(`Decision timing · ${offset ?? 'unknown'}`, { tag: '@component' }, async ({ page }) => {
    const now = new Date(2026, 11, 12, 9, 12).getTime();
    const due = offset == null ? undefined : now + offset * 60_000;
    await open(page, undefined, true, true, { now, due });
    const pane = page.locator('[data-part=inline-decision]');
    await expect(pane.getByRole('radio').first()).toBeVisible();
    if (offset == null) {
      await expect(pane.locator('time')).toHaveCount(0);
      await expect(pane.locator('[data-tone=attention]')).toHaveText('À décider');
    } else {
      await expect(pane.locator('time')).toContainText(offset <= 0 ? 'Échéance dépassée' : '13/12/2026');
    }
  });
}

test('A legacy rank without its reason does not imply a tie', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    const items = board.needsYou.questions.items;
    if (items.some(q => q.id === 'group')) return;
    for (const q of items) {
      if (q.id !== 'q2' && q.id !== 'q5') continue;
      q.actionable = true;
      q.priority = q.id === 'q2' ? 0 : 1;
      delete q.priorityReason;
    }
  }, true, true);
  const dialog = await reviewChoices(page);
  await dialog.getByText('Envoyer les 3 réponses').click();
  await expect(dialog.getByText(/Zendesk.*priorité supérieure/)).toBeVisible();
});

test('Returning to a narrow Fil keeps the journal row anchored as previews load', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, undefined, true, true, { compare: true });
  const image = page.getByRole('button', { name: /Agrandir.*Griser/ });
  await expect(image).toBeVisible();
  const row = page.locator('[data-seq]').nth(2);
  await row.evaluate((el) => el.scrollIntoView({ block: 'start' }));
  const y = (await row.boundingBox())!.y;
  await page.keyboard.press('3');
  await expect(page.getByRole('main', { name: 'Fleet · Flotte' })).toBeVisible();
  await page.keyboard.press('1');
  await expect(image).toBeVisible();
  await expect.poll(async () => Math.abs((await row.boundingBox())!.y - y)).toBeLessThan(2);
});

test('J from a radio acknowledges the return summary', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const summary = page.locator('[data-part=return]');
  await expect(summary).toBeVisible();
  const marks: unknown[] = [];
  const original = rig.chat.handle;
  rig.chat.handle = (q) => {
    if (q.read?.mark) marks.push(q.read);
    return original(q);
  };
  await page.getByRole('radio').first().focus();
  expect(marks).toHaveLength(0);
  await page.keyboard.press('j');
  await expect.poll(() => marks.length).toBe(1);
});

test('A partial index limits the project list and position counter', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => { board.needsYou.questions.more = 3; }, true, true);
  await expect(page.locator('[data-part=projects]')).toContainText('8 sur 11');
  await expect(page.locator('[data-part=decision-detail]')).toContainText('1 / 8 affichées sur 11');
});

test('Closing review returns to the visible reply button after previews load', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, undefined, true, true, { compare: true });
  const image = page.getByRole('button', { name: /Agrandir.*Griser/ });
  await expect(image).toBeVisible();
  const reply = page.locator('[data-action=decide]');
  await page.getByRole('main').evaluate(el => { el.scrollTop = 690; });
  await reply.scrollIntoViewIfNeeded();
  const top = async () => reply.evaluate(el => el.getBoundingClientRect().top);
  const before = await top();
  await reply.click();
  await page.getByRole('dialog').getByText('Plus tard').click();
  await expect(image).toBeVisible();
  await expect(reply).toBeFocused();
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expect(reply).toBeInViewport({ ratio: 1 });
  expect(Math.abs(await top() - before)).toBeLessThan(1);
  await page.keyboard.press('3');
  await page.keyboard.press('1');
  await expect(reply).toBeFocused();
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  expect(Math.abs(await top() - before)).toBeLessThan(1);
});

for (const change of ['pause', 'offline'] as const) {
  test(`Snapshot change (${change}) growing the priority desk anchors the journal only once`, { tag: '@flow' }, async ({ page }) => {
    let paused = false;
    await page.setViewportSize({ width: 900, height: 640 });
    const rig = await open(page, (board) => { board.paused = paused; }, true, true);
    await page.addStyleTag({ content:
      'body:has([data-part=status] [data-tone=warning]) [data-part=priority]::after { content: ""; display: block; height: 150px }',
    });
    const desk = page.locator('[data-part=priority]');
    await expect(page.getByRole('radio').first()).toBeVisible();
    const height = (await desk.boundingBox())!.height;
    const row = page.locator('[data-seq]').nth(5);
    await row.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    const y = (await row.boundingBox())!.y;
    paused = change === 'pause';
    rig.state.offline = change === 'offline';
    await rig.refresh();
    await expect(page.getByRole('status').first()).toHaveText(paused ? 'Fleet en pause' : 'Connexion interrompue');
    await page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
    expect((await desk.boundingBox())!.height).toBeGreaterThan(height + 100);
    expect(Math.abs((await row.boundingBox())!.y - y)).toBeLessThan(2);
  });
}

test('a clock-only priority resize anchors the journal once', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  await page.setViewportSize({ width: 900, height: 640 });
  const now = Date.parse('2026-03-10T12:00:00Z');
  let at = new Date(now).toISOString();
  await open(page, (board) => { board.at = at; }, true, true, { now });
  await expect(page.getByRole('radio').first()).toBeVisible();
  const desk = page.locator('[data-part=priority]');
  const row = page.locator('[data-seq]').nth(5);
  const height = (await desk.boundingBox())!.height;
  at = new Date(now + 5000).toISOString();
  await page.addStyleTag({ content:
    `body:has([data-part=status] time[datetime="${at}"]) [data-part=priority]::after { content: ""; display: block; height: 150px }`,
  });
  await row.evaluate((el) => el.scrollIntoView({ block: 'start' }));
  const y = (await row.boundingBox())!.y;
  await page.clock.fastForward(5000);
  await expect(page.locator('[data-part=status] time')).toHaveAttribute('datetime', at);
  await page.clock.runFor(64);
  expect((await desk.boundingBox())!.height).toBeGreaterThan(height + 100);
  expect(Math.abs((await row.boundingBox())!.y - y)).toBeLessThan(2);
});

test('a timezone change refreshes journal dates on an otherwise identical poll', { tag: '@flow' }, async ({ page }) => {
  const session = await page.context().newCDPSession(page);
  await session.send('Emulation.setTimezoneOverride', { timezoneId: 'Europe/Paris' });
  await page.clock.install();
  const now = Date.parse('2026-08-03T10:00:00Z');
  await open(page, (board) => {
    board.at = new Date(now).toISOString();
    board.desktop.feed.events = board.desktop.feed.events.map((entry) => ({ ...entry, at: '2026-03-10T23:30:00Z' }));
  }, false, false, { now });
  const day = page.locator('[data-part=day]').first();
  await expect(day).toHaveText('mercredi 11/03/2026');
  await session.send('Emulation.setTimezoneOverride', { timezoneId: 'America/New_York' });
  await page.clock.fastForward(5000);
  await expect(day).toHaveText('mardi 10/03/2026', { timeout: 1500 });
});
