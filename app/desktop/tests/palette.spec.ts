import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { order } from './factory';
import { about, appWindow, headline, journal, open, request, reviewChoices, seedMessages, talk } from './rig';

type Rig = Awaited<ReturnType<typeof open>>;

const palette = (page: Page) => page.getByRole('dialog', { name: 'Rechercher' });
const box = (page: Page) => page.getByRole('searchbox', { name: 'Rechercher une destination' });
const entry = (page: Page, text: string | RegExp) => palette(page).getByRole('option', { name: text });
const here = (page: Page) => page.locator('nav [aria-current=page]');
/** Without what each view showed at its last visit, which going there writes, nor the works in hand, which opening one writes. */
const storage = (page: Page) =>
  page.evaluate(() =>
    JSON.stringify(Object.entries(localStorage).filter(([key]) => !/^fleet:(seen|in-hand):/.test(key)).sort()),
  );
/** The row, card or title that has the focus. The headline has it for the request under it. */
const focused = (page: Page) =>
  page.evaluate(() => {
    const at = document.activeElement!;
    const asked = at.matches('[data-part=day] h1') && document.querySelector('[data-part=lead] [data-target]');
    return (asked || at).closest('[data-target]')?.getAttribute('data-target');
  });

async function find(page: Page, words: string) {
  await page.keyboard.press('Control+k');
  await expect(box(page)).toBeFocused();
  await box(page).fill(words);
}

/** Nothing but readings may leave the page. */
function onlyReads(calls: ReturnType<typeof journal>) {
  for (const call of calls) {
    expect(Object.keys(call)).toHaveLength(1);
    if (call.read) expect(call.read.mark).toBe(false);
    else if (call.decision) expect('id' in call.decision && call.decision.id).toBeTruthy();
    else {
      expect(Object.keys(call)).toEqual(['conversation']);
      expect(call.conversation?.open).toBeUndefined();
    }
  }
}

/** Two pull requests numbered 42, a late one, and an inert decision. */
function adjust(board: Reading) {
  const pr = board.prs!.groups![0].items[0];
  board.prs!.groups![0].items = [
    pr,
    {
      ...pr,
      repo: 'Atelier/Docs',
      number: 42,
      title: 'Réécrire le guide',
      updatedAt: '2020-01-01T00:00:00Z',
    },
  ];
  board.prs!.requests = [{ repo: 'atelier/docs', number: 42, title: 'Guide relu', author: 'lea' }];
}

const pendingMessage = 'Où en est la migration ?';

/** A message the daemon has recorded but whose receipt never came back. */
async function unsettled(page: Page, shape = adjust) {
  let tick = 0;
  const later = (b: Reading) => {
    shape(b);
    b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
  };
  const rig = await open(page, later, true, true, { prepare: (chat) => seedMessages(chat, 2) });
  rig.chat.state.failAck = true;
  const held = rig.holdRequest('operation');
  const input = page.getByRole('textbox', { name: 'Message au Chief' });
  await input.fill(pendingMessage);
  await input.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await page.getByRole('main').focus();
  await page.keyboard.press('p');
  await expect(here(page)).toHaveAccessibleName('Mes PR');
  held.release('timeout');
  return rig;
}

for (const [name, words, option, lit, space, target] of [
  ['an owner PR', '#42 réécrire', /Réécrire le guide/, 'Guide relu À relire', 'Mes PR', /^personal:atelier\/docs#42$/],
  ['a review', 'atelier/docs#42 relu', /Guide relu/, 'Guide relu À relire', 'Reviews', /^reviews:atelier\/docs#42$/],
  ['an inert decision', 'zendesk', /./, /^Aujourd’hui/, 'Aujourd’hui', /^question:/],
] as const)
  test(`T22 · S9 · the palette reaches ${name} and writes nothing`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, adjust, true, true);
    await page.keyboard.press('p');
    const before = await storage(page);
    const calls = journal(rig.chat);
    await find(page, words);
    const group = name.includes('decision')
      ? palette(page).getByRole('group', { name: 'Décisions' }).getByRole('option').first()
      : entry(page, option);
    await group.click();
    await expect(palette(page)).toHaveCount(0);
    await expect(here(page)).toHaveAccessibleName(lit);
    if (space === 'Aujourd’hui') await expect(page.getByRole('region', { name: 'Aujourd’hui', exact: true })).toBeVisible();
    else await expect(page.getByRole('main', { name: 'Fleet · ' + space })).toBeVisible();
    await expect.poll(() => focused(page)).toMatch(target);
    if (name.includes('decision')) {
      const card = page.locator('[data-part=readonly-decision]');
      await expect(card).toContainText('Zendesk');
      await expect(page.locator('[data-part=ask-decision]')).toHaveCount(0);
    }
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await rig.refresh();
    expect(await storage(page)).toBe(before);
    onlyReads(calls);
  });

test('S9 · the two pull requests 42 stay apart', { tag: '@flow' }, async ({ page }) => {
  await open(page, adjust, true, true);
  await find(page, 'atelier/docs #42');
  const rows = palette(page).getByRole('option');
  await expect(rows).toHaveText([
    'Guide reludocs',
    'Réécrire le guideAtelier/Docs #42 · Mes PR',
  ]);
});

test('S9 · the hour filter gives way to the row it hides', { tag: '@flow' }, async ({ page }) => {
  await open(page, adjust, true, true);
  await page.keyboard.press('p');
  await page.keyboard.press('h');
  await expect(page.getByRole('checkbox')).toBeChecked();
  await expect(page.locator('summary', { hasText: 'Réécrire le guide' })).toHaveCount(0);
  await find(page, 'réécrire');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('checkbox')).not.toBeChecked();
  await expect(page.locator('summary', { hasText: 'Réécrire le guide' })).toBeFocused();
});

for (const [name, words, space, forget] of [
  ['PR', 'réécrire', 'Mes PR', (b: Reading) => b.prs!.groups!.forEach((g) => (g.items = []))],
  ['decision', 'zendesk', 'Aujourd’hui', (b: Reading) => (b.needsYou.questions.items = [])],
] as const)
  test(`S9 · a ${name} gone since is told on the title`, { tag: '@flow' }, async ({ page }) => {
    let gone = false;
    let after = 0;
    await open(
      page,
      (b) => {
        adjust(b);
        if (!gone) return;
        forget(b);
        after++;
      },
      true,
      true,
    );
    await find(page, words);
    const option = (name === 'decision' ? palette(page).getByRole('group', { name: 'Décisions' }) : palette(page))
      .getByRole('option')
      .first();
    await expect(option).toBeVisible();
    gone = true;
    await expect.poll(() => after, { timeout: 15000 }).toBeGreaterThan(1);
    await expect(option).toBeVisible();
    await option.click();
    if (space === 'Aujourd’hui') await expect(page.getByRole('region', { name: 'Aujourd’hui', exact: true })).toBeVisible();
    else await expect(page.getByRole('main', { name: 'Fleet · ' + space })).toBeVisible();
    await expect(page.getByText('Absent du dernier relevé')).toBeInViewport();
    if (space === 'Aujourd’hui') await expect(headline(page)).toBeFocused();
    else await expect(page.locator('h1:visible').first()).toBeFocused();
    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    await page.keyboard.press('0');
    await expect(page.getByText('Absent du dernier relevé')).toHaveCount(0);
  });

async function deferred(page: Page, rig: Rig) {
  const calls = journal(rig.chat);
  const before = await storage(page);
  await find(page, 'aujourd');
  await page.keyboard.press('Enter');
  await expect(here(page)).toHaveAccessibleName(/^Aujourd’hui/);
  await expect(talk(page).getByText('Envoi à vérifier')).toBeVisible();
  await expect(talk(page).locator('[data-part=message]').last()).toContainText(pendingMessage);
  await expect(talk(page).getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
  await rig.refresh();
  await rig.refresh();
  await expect.poll(() => calls.filter((q) => q.conversation).length).toBeGreaterThan(1);
  await expect(talk(page).getByText('Envoi à vérifier')).toBeVisible();
  expect(await storage(page)).toBe(before);
  onlyReads(calls);
  return calls;
}

async function settled(page: Page, calls: ReturnType<typeof journal>) {
  await expect(talk(page).getByText('Envoi à vérifier')).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: 'Message au Chief' })).toHaveValue('');
  expect(await storage(page)).not.toContain(pendingMessage);
  expect(calls.filter((q) => q.operation)).toHaveLength(1);
  expect(calls.filter((q) => q.message)).toEqual([]);
}

test('T22 · S9a · a pending message waits for a click', { tag: '@flow' }, async ({ page }) => {
  const rig = await unsettled(page);
  const calls = await deferred(page, rig);
  await talk(page).getByRole('button', { name: 'Vérifier l’envoi' }).click();
  await settled(page, calls);
});

test('T22 · S9b · the key 0 checks a pending message from another space', { tag: '@flow' }, async ({ page }) => {
  const rig = await unsettled(page);
  const calls = await deferred(page, rig);
  await page.keyboard.press('p');
  await page.keyboard.press('0');
  await settled(page, calls);
});

for (const [what, group, words] of [['An agent', 'Agents', 'iris'], ['A check', 'À vérifier', 'oscar'], ['A machine', 'Menu', 'ce poste']])
for (const from of ['inside Aujourd’hui', 'from another space'])
  test(`${what} chosen in the search, ${from}, leaves a pending message unchecked`, { tag: '@flow' }, async ({ page }) => {
    const rig = await unsettled(page, (board) => {
      adjust(board);
      Object.assign(board.desktop.missions[2].members[0], {
        generation: '1'.repeat(64),
        pane: { agent: 'Iris', state: 'working', harness: 'Codex' },
      });
      board.needsYou.blocked = { items: [{ name: 'Oscar' }], more: 0 };
    });
    const calls = from === 'inside Aujourd’hui' ? await deferred(page, rig) : journal(rig.chat);
    await find(page, words);
    await palette(page).getByRole('group', { name: group }).getByRole('option').first().click();
    if (what === 'An agent') await expect(page.getByRole('complementary', { name: /^Discussion · Iris/ })).toBeVisible();
    else if (what === 'A check') await expect(page.locator('[data-part=request-from]')).toHaveText('Oscar, à vérifier\u00a0:');
    else await expect(page.getByRole('region', { name: 'Ce poste', exact: true })).toBeVisible();
    await expect(here(page)).toHaveAccessibleName(what === 'An agent' ? 'Synchroniser les tickets En cours' : what === 'A machine' ? 'Ce poste' : /^Aujourd’hui/);
    if (what === 'An agent') {
      await page.keyboard.press('Escape');
      await expect(here(page)).toHaveAccessibleName(from === 'inside Aujourd’hui' ? /^Aujourd’hui/ : 'Mes PR');
      if (from !== 'inside Aujourd’hui') {
        await find(page, 'aujourd');
        await page.keyboard.press('Enter');
        await expect(here(page)).toHaveAccessibleName(/^Aujourd’hui/);
      }
    }
    await expect(talk(page).getByText('Envoi à vérifier')).toBeVisible();
    const reads = calls.filter((q) => q.conversation).length;
    await rig.refresh();
    await expect.poll(() => calls.filter((q) => q.conversation).length).toBeGreaterThan(reads);
    expect(calls.filter((q) => q.operation)).toEqual([]);
    await talk(page).getByRole('button', { name: 'Vérifier l’envoi' }).click();
    await settled(page, calls);
  });

test('Escape before the page of an agent is fully drawn goes back where it was opened, and checks no pending message', { tag: '@flow' }, async ({ page }) => {
  const rig = await unsettled(page, (board) => {
    adjust(board);
    Object.assign(board.desktop.missions[2].members[0], {
      generation: '1'.repeat(64),
      pane: { agent: 'Iris', state: 'working', harness: 'Codex' },
    });
  });
  const calls = journal(rig.chat);
  await find(page, 'iris');
  const agent = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option').first();
  await expect(agent).toBeVisible();
  /** In one task, React has no time for the drawing that it has put off. */
  const opened = await agent.evaluate(async (el: HTMLElement) => {
    el.click();
    for (let i = 0; i < 10; i++) await Promise.resolve();
    const shown = document.querySelector('nav [aria-current=page]')?.textContent;
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    return shown;
  });
  expect(opened).toContain('Synchroniser les tickets');
  await expect(here(page)).toHaveAccessibleName('Mes PR');
  await find(page, 'aujourd');
  await page.keyboard.press('Enter');
  await expect(here(page)).toHaveAccessibleName(/^Aujourd’hui/);
  await expect(talk(page).getByText('Envoi à vérifier')).toBeVisible();
  expect(calls.filter((q) => q.operation)).toEqual([]);
});

for (const [when, words] of [['nothing is chosen', null], ['a check is chosen in the search', 'oscar']] as const)
  test(`A message whose receipt is lost on Fleet is found at the next reading, when ${when}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, (board) => {
      adjust(board);
      board.needsYou.blocked = { items: [{ name: 'Oscar' }], more: 0 };
    }, true, true);
    const { handle } = rig.chat;
    let silent = true;
    rig.chat.handle = (q) => {
      const reply = handle(q);
      return silent && (q.message || q.operation) ? 'timeout' : reply;
    };
    const message = page.getByRole('textbox', { name: 'Message au Chief' });
    await message.fill('Où en est la démo ?');
    await message.press('Enter');
    await expect(talk(page).getByText('Envoi à vérifier')).toBeVisible();
    if (words) {
      await find(page, words);
      await palette(page).getByRole('group', { name: 'À vérifier' }).getByRole('option').first().click();
      await expect(page.locator('[data-part=request-from]')).toHaveText('Oscar, à vérifier\u00a0:');
      await expect(talk(page).getByText('Envoi à vérifier')).toBeVisible();
    }
    silent = false;
    await rig.refresh();
    await expect(talk(page).getByText('Envoi à vérifier')).toHaveCount(0);
    await expect(message).toHaveValue('');
    expect(rig.chat.turns).toHaveLength(1);
  });

test('C2 · an open general conversation keeps its mode', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, adjust, true, true);
  const message = page.getByRole('textbox', { name: 'Message au Chief' });
  await message.fill('Brouillon en cours');
  await page.getByRole('main').focus();
  await find(page, 'aujourd');
  await page.keyboard.press('Enter');
  await expect(headline(page)).toBeFocused();
  await expect(message).toHaveValue('Brouillon en cours');
  rig.chat.state.failAck = true;
  await message.focus();
  await page.keyboard.press('Control+Enter');
  await expect(message).toHaveValue('', { timeout: 15000 });
});

test(
  'C2 · the list is searched by words and works from the keyboard',
  { tag: '@component' },
  async ({ page }) => {
    await open(page, adjust, true, true);
    const trigger = page.getByRole('button', { name: 'Chercher', exact: true });
    await trigger.focus();
    await page.keyboard.press('Control+k');
    const groups = palette(page).locator('[cmdk-group-heading]');
    await expect(groups).toHaveText(['À toi', 'Sans toi', 'Vues', 'Décisions']);
    await expect(palette(page).getByRole('option', { name: 'Mes PR' }).locator('kbd')).toHaveText('1');
    await expect(palette(page).getByRole('option').locator('kbd'), 'a space has a key, what waits has none').toHaveCount(3);
    await expect(palette(page).getByText(/Écris un mot/)).toBeVisible();
    await box(page).fill('REVIEWS  introuvable');
    await expect(palette(page).getByRole('status')).toHaveText(
      'Aucun résultat pour « REVIEWS  introuvable ».',
    );
    await expect(palette(page).getByRole('option')).toHaveCount(0);
    await box(page).fill('reecrire GUIDE');
    await expect(palette(page).getByRole('option')).toHaveCount(1);
    await box(page).fill('');
    const selected = palette(page).locator('[aria-selected=true]');
    const first = (await palette(page).getByRole('option').first().textContent())!;
    const second = (await palette(page).getByRole('option').nth(1).textContent())!;
    await expect(selected).toHaveText(first);
    await page.keyboard.press('ArrowDown');
    await expect(selected).toHaveText(second);

    // While a word is being composed, Enter belongs to the input method.
    await box(page).dispatchEvent('keydown', { key: 'Enter', isComposing: true });
    await expect(palette(page)).toBeVisible();
    // A click beside it closes nothing, Escape does and gives the focus back.
    await page.mouse.click(3, 400);
    await expect(palette(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(palette(page)).toHaveCount(0);
    await expect(trigger).toBeFocused();
  },
);

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `G10 · one mark for the active entry, one for the field, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      await open(page, adjust, true, true);
      await page.keyboard.press('Control+k');
      await expect(box(page)).toBeFocused();
      const [tint, line, ring] = await palette(page).evaluate((dialog) => {
        const probe = dialog.appendChild(document.createElement('i'));
        const colors = ['--surface-strong', '--input', '--ring'].map((token) => {
          probe.style.color = `var(${token})`;
          return getComputedStyle(probe).color;
        });
        probe.remove();
        return colors;
      });
      const rows = await palette(page)
        .getByRole('option')
        .evaluateAll((all) =>
          all.map((el) => {
            const bar = getComputedStyle(el, '::before');
            const range = document.createRange();
            range.selectNodeContents(el.firstElementChild!);
            return {
              active: el.getAttribute('aria-selected') === 'true',
              outline: getComputedStyle(el).outlineStyle,
              ground: getComputedStyle(el).backgroundColor,
              bar: bar.content === 'none' ? null : [bar.position, bar.width, bar.backgroundColor],
              text: range.getBoundingClientRect().left,
            };
          }),
        );
      const active = rows.filter((row) => row.active);
      const others = rows.filter((row) => !row.active);
      expect(active).toHaveLength(1);
      expect(others.length).toBeGreaterThan(2);
      expect(active[0]).toMatchObject({ outline: 'none', ground: tint, bar: null });
      for (const row of others) {
        expect(row).toMatchObject({ outline: 'none', ground: 'rgba(0, 0, 0, 0)', bar: null });
        expect(Math.abs(row.text - active[0].text)).toBeLessThanOrEqual(0.5);
      }
      const field = await box(page).evaluate((el) => {
        const s = getComputedStyle(el);
        return [s.borderTopColor, s.borderTopWidth, s.outline];
      });
      expect(field).toEqual([line, '1px', `2px solid ${ring}`]);
    },
  );

/** Let the owner use the keyboard before a busy window draws its next frame. */
async function holdDraw(page: Page) {
  const held = await page.evaluateHandle(() => {
    const draw = window.requestAnimationFrame;
    const pending: FrameRequestCallback[] = [];
    window.requestAnimationFrame = (then) => pending.push(then);
    return () => {
      window.requestAnimationFrame = draw;
      for (const then of pending) then(performance.now());
    };
  });
  return () => held.evaluate((draw) => draw());
}

test('Enter on the search close button leaves the current space intact', { tag: '@flow' }, async ({ page }) => {
  await open(page, adjust, true, true);
  await page.keyboard.press('p');
  await expect(here(page)).toHaveAccessibleName('Mes PR');
  const draw = await holdDraw(page);
  await find(page, 'Reviews');
  const close = palette(page).getByRole('button', { name: 'Fermer' });
  await close.focus();
  await expect(close).toBeFocused();
  await draw();
  await page.keyboard.press('Enter');
  await expect(palette(page)).toHaveCount(0);
  await expect(here(page)).toHaveAccessibleName('Mes PR');
});

test('What is written before the search is drawn goes to it, and sends no message', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, adjust, true, true);
  const message = page.getByPlaceholder('Écrire au Chief…');
  await message.fill('Un début');
  const sent = rig.chat.turns.length;
  /** A busy window is long to draw. */
  await page.evaluate(() => void (window.requestAnimationFrame = () => 0));
  await page.keyboard.press('Control+k');
  await page.keyboard.type('reviews');
  await expect(box(page)).toHaveValue('reviews');
  await page.keyboard.press('Enter');
  await expect(here(page)).toHaveAccessibleName('Reviews');
  await expect(message).toHaveValue('Un début');
  expect(rig.chat.turns).toHaveLength(sent);
});

test('Enter pressed before a dialog chosen in the search is drawn sends nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, adjust, true, true);
  const message = page.getByPlaceholder('Écrire au Chief…');
  await message.fill('Un début');
  const sent = rig.chat.turns.length;
  await find(page, 'raccourcis');
  await page.keyboard.press('ArrowUp');
  await expect(palette(page).locator('[aria-selected=true]')).toHaveText('Raccourcis');
  await page.evaluate(() => void (window.requestAnimationFrame = () => 0));
  await page.keyboard.press('Enter');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog', { name: 'Raccourcis' })).toBeVisible();
  await page.waitForTimeout(300);
  await expect(message).toHaveValue('Un début');
  expect(rig.chat.turns).toHaveLength(sent);
});

test('The alerts that a busy window is late to show leave the keyboard to a search opened since', { tag: '@flow' }, async ({ page }) => {
  await open(page, adjust, true, true);
  const draw = await holdDraw(page);
  await find(page, 'alertes');
  await page.keyboard.press('Enter');
  await expect(palette(page)).toHaveCount(0);
  await page.keyboard.press('Control+k');
  await expect(box(page)).toBeFocused();
  await draw();
  await expect(box(page)).toBeFocused();
});

test('Moving back up keeps each result below the sticky search field', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 420 });
  await open(page, adjust, true, true);
  await find(page, '');
  const rows = palette(page).getByRole('option');
  const selected = palette(page).locator('[role=option][aria-selected=true]');
  const total = await rows.count();
  expect(total).toBeGreaterThan(5);
  for (let i = total - 1; i > 0; i--) {
    await page.keyboard.press('ArrowUp');
    await expect(rows.nth(i)).toHaveAttribute('aria-selected', 'true');
    const field = await box(page).boundingBox();
    expect((await selected.boundingBox())!.y).toBeGreaterThanOrEqual(field!.y + field!.height);
  }
});

test(
  'S2.1 · the palette finds verifications and omissions, puts the one chosen first and writes nothing',
  { tag: '@flow' },
  async ({ page }) => {
    let vanish = false;
    let tick = 0;
    const rig = await open(
      page,
      (b) => {
        b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
        b.needsYou.questions = { items: [], more: 0 };
        if (vanish) {
          b.needsYou.blocked = { items: [], more: 0 };
          b.needsYou.trust = { items: [], more: 0 };
          return;
        }
        b.needsYou.blocked = { items: [{ name: 'worker-paiement' }], more: 0 };
        b.needsYou.trust = {
          items: [{ project: 'api' }, { project: 'billing' }, { project: 'api' }],
          more: 2,
        };
      },
      true,
      true,
      { eligible: false },
    );

    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    const before = await storage(page);
    const calls = journal(rig.chat);

    await find(page, 'billing');
    const billingOption = palette(page).getByRole('group', { name: 'À vérifier' }).getByRole('option', { name: /billing/ });
    await expect(billingOption).toBeVisible();
    await billingOption.click();
    await expect(palette(page)).toHaveCount(0);
    await expect(here(page)).toHaveAccessibleName(/^Aujourd’hui/);
    await expect(headline(page)).toBeFocused();
    await expect(request(page)).toContainText('billing, à vérifier\u00a0:');

    // Homonyms both appear in Palette.
    await find(page, 'api');
    await expect(palette(page).getByRole('group', { name: 'À vérifier' }).getByRole('option', { name: /api/ })).toHaveCount(2);
    await page.keyboard.press('Escape');

    // Found by its whole name.
    await find(page, 'worker-paiement');
    await palette(page).getByRole('option', { name: /Worker paiement/ }).click();
    await expect(headline(page)).toBeFocused();
    await expect(request(page)).toContainText('Worker paiement, à vérifier\u00a0:');

    await find(page, 'hors du relevé');
    await palette(page).getByRole('option', { name: /hors du relevé/ }).click();
    await expect(headline(page)).toBeFocused();
    await expect(page.locator('[data-part=top]').getByText('Deux demandes ne sont pas dans ce relevé.')).toBeInViewport();

    expect(await storage(page)).toBe(before);
    onlyReads(calls);

    // If all verifications disappear while palette is open, selecting one announces absence on h1.
    await find(page, 'worker-paiement');
    const goneOption = palette(page).getByRole('option', { name: /Worker paiement/ });
    await expect(goneOption).toBeVisible();
    vanish = true;
    const beforePoll = tick;
    await expect.poll(() => tick, { timeout: 15000 }).toBeGreaterThan(beforePoll);
    await goneOption.click();
    await expect(page.getByText('Absent du dernier relevé')).toBeVisible();
    await expect(headline(page)).toBeFocused();
  },
);

test('S2.1 · of two checks that read the same, the search opens the one that was chosen', { tag: '@flow' }, async ({ page }) => {
  const ids = ['01K1', '01K2'];
  const rig = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
    b.needsYou.proposals = { items: ids.map((id) => ({ id, agent: 'Factures', summary: 'Publier la version' })), more: 0 };
  }, true, true);
  const messages = page.locator('[data-part=message]');
  for (const [i, id] of [...ids.entries()].reverse()) {
    await find(page, 'Publier la version');
    await entry(page, /Publier la version/).nth(i).click();
    await request(page).getByRole('button', { name: 'M’en parler' }).click();
    await talk(page).press('Enter');
    await expect(messages).toHaveCount(ids.length - i);
    expect(rig.chat.turns.at(-1)!.message).toContain(`check:proposal:${id} Factures`);
  }
});

test(
  'S2.1 · searching a verification during an active decision draft keeps the draft intact',
  { tag: '@flow' },
  async ({ page }) => {
    await open(
      page,
      (b) => {
        b.needsYou.trust = { items: [{ project: 'api' }, { project: 'billing' }], more: 0 };
      },
      true,
      true,
      { eligible: false },
    );
    const card = page.locator('[data-part=ask-decision]');
    await card.getByRole('radio', { name: /Griser/ }).check();
    await find(page, 'billing');
    await palette(page).getByRole('option', { name: /billing/ }).click();
    await expect(request(page)).toContainText('billing, à vérifier\u00a0:');
    await page.locator('[data-part=works]').getByRole('button', { name: /MCP/ }).click();
    await expect(card.getByRole('radio', { name: /Griser/ })).toBeChecked();
  },
);

test('T1 · a palette jump selects the review in both the detail and the discussion', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rig = await open(page, board => {
    adjust(board);
    board.desktop.watch = [];
    board.desktop.history.items = [];
    board.prs!.requests!.unshift({ repo: 'atelier/portail', number: 42, title: 'Portail', author: 'alice' });
  }, true, true);
  await page.getByRole('main').focus();
  await page.keyboard.press('r');
  const list = page.locator('[data-part=reviews-desk]');
  await list.getByRole('button', { name: /Portail/ }).click();
  const sheet = page.getByRole('region', { name: 'Détail de la review' });
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Portail');
  await find(page, 'atelier/docs#42 relu');
  await entry(page, /Guide relu/).click();
  await expect.poll(() => focused(page)).toBe('reviews:atelier/docs#42');
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Guide relu');
  await rig.refresh();
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Guide relu');
  await sheet.locator('[data-part=act]').getByRole('button', { name: 'En parler à Fleet' }).click();
  await expect(about(page)).toHaveText('À propos de la PR atelier/docs #42');
});

test('T2 · explain the pending decision instead of reporting another as missing', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await open(page, undefined, true, true);
  const card = await reviewChoices(page);
  rig.chat.decisions.flags.lost = true;
  const held = rig.holdRequest('decision');
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
  await find(page, 'raccourcis');
  await entry(page, /raccourcis du menu précédent/).click();
  await expect(page.getByText(/Un envoi attend sa confirmation/)).toBeVisible();
  await expect(page.getByText('Absent du dernier relevé')).toHaveCount(0);
  expect(await focused(page)).toBe('question:group');
  expect(rig.chat.decisions.calls).toHaveLength(1);
  held.release('timeout');
});

for (const key of ['p', 'r']) {
  test(`T2 · slash from ${key} focuses the message after navigation`, { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true);
    await page.getByRole('main').focus();
    await page.keyboard.press(key);
    await expect(here(page)).toContainText(key === 'p' ? 'Mes PR' : 'Reviews');
    await page.keyboard.press('/');
    const input = page.getByRole('textbox', { name: 'Message au Chief' });
    await expect(input).toBeFocused();
    await page.keyboard.press('p');
    await expect(input).toHaveValue('p');
  });
}

test('The search begins with À toi, Sans toi, Finis, and Enter on nothing starts a new work', { tag: '@flow' }, async ({ page }) => {
  const at = Date.parse('2026-12-16T08:45:00Z');
  const waiting = [
    order('dark', 'ready', at, { title: 'Thème sombre', project: 'portail', who: 'owner', action: 'merge PR #12 on GitHub' }),
    order('import', 'building', at - 60_000, {
      title: 'Importer les contacts',
      project: 'portail',
      who: 'owner',
      action: 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry import`',
    }),
  ];
  const going = Array.from({ length: 8 }, (_, i) => order(`go-${i + 1}`, 'building', at - i * 1000, { title: `Travail ${i + 1}`, project: 'portail' }));
  const done = Array.from({ length: 7 }, (_, i) => order(`done-${i + 1}`, 'delivered', at - i * 1000, { title: `Fini ${i + 1}`, project: 'portail' }));
  await open(page, (b) => { b.desktop.missions = []; b.needsYou.questions.items = []; b.prs = { total: 0, read: 0, groups: [], requests: [] }; }, true, true, {
    now: at,
    today: true,
    prepare({ factory }) {
      Object.assign(factory, { enabled: true, acts: true, projects: ['portail'], orders: [...waiting, ...going, ...done] });
    },
  });
  await page.keyboard.press('Control+k');
  const headings = palette(page).locator('[cmdk-group-heading]');
  await expect(headings).toHaveText(['À toi', 'Sans toi', 'Vues']);
  const mine = palette(page).getByRole('group', { name: 'À toi' }).getByRole('option');
  await expect(mine).toHaveCount(2);
  await expect(mine.first().locator('svg[data-part=ring]')).toHaveCount(1);
  await expect(mine.first()).toContainText('Thème sombre');
  await expect(mine.first()).toContainText('portail');
  await expect(palette(page).getByRole('group', { name: 'Sans toi' }).getByRole('option')).toHaveCount(6);
  await expect(palette(page).getByRole('group', { name: 'Finis' })).toHaveCount(0);

  await box(page).fill('Travail 8');
  await expect(palette(page).getByRole('group', { name: 'Sans toi' }).getByRole('option')).toHaveCount(1);

  await box(page).fill('Fini');
  const finished = palette(page).getByRole('group', { name: 'Finis' }).getByRole('option');
  await expect(finished).toHaveCount(5);
  await expect(finished.first().locator('svg[data-part=ring]')).toHaveCount(1);

  await box(page).fill('Thème sombre');
  await page.keyboard.press('Enter');
  await expect(palette(page)).toHaveCount(0);
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();

  await find(page, 'Réparer le filtre des factures');
  await expect(palette(page).getByRole('option')).toHaveCount(0);
  await expect(palette(page).getByRole('status')).toHaveText('Rien ne porte ce nom. Entrée en fait un nouveau travail.');
  // WebKit IME leaves only keyCode 229 on Enter: composition never starts a new work.
  await box(page).evaluate((el) => {
    const event = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    Object.defineProperty(event, 'keyCode', { value: 229 });
    el.dispatchEvent(event);
  });
  await expect(palette(page)).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(palette(page)).toHaveCount(0);
  const field = page.getByRole('form', { name: 'Nouveau travail' }).getByLabel('Demande');
  await expect(field).toHaveValue('Réparer le filtre des factures');

  // An existing non-blank draft is never replaced by Enter on an empty search.
  await field.fill('Garder ce brouillon précis');
  await page.keyboard.press('Control+k');
  await box(page).fill('Un tout autre travail');
  await expect(palette(page).getByRole('option')).toHaveCount(0);
  await page.keyboard.press('Enter');
  await expect(palette(page)).toHaveCount(0);
  await expect(field).toHaveValue('Garder ce brouillon précis');
  const stored = await page.evaluate(() =>
    Object.entries(localStorage).find(([k]) => k.endsWith(':order:draft'))?.[1] ?? '',
  );
  expect(stored).toContain('Garder ce brouillon précis');
});
