import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { journal, open, seedMessages, talk } from './rig';

type Rig = Awaited<ReturnType<typeof open>>;

const palette = (page: Page) => page.getByRole('dialog', { name: 'Rechercher' });
const box = (page: Page) => page.getByRole('searchbox', { name: 'Rechercher une destination' });
const entry = (page: Page, text: string | RegExp) => palette(page).getByRole('option', { name: text });
const here = (page: Page) => page.locator('nav [aria-current]');
const storage = (page: Page) => page.evaluate(() => JSON.stringify(Object.entries(localStorage).sort()));
/** The row, card or title that has the focus. */
const focused = (page: Page) =>
  page.evaluate(() => document.activeElement!.closest('[data-target]')?.getAttribute('data-target'));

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
    else {
      expect(Object.keys(call)).toEqual(['conversation']);
      expect(call.conversation?.open).toBeUndefined();
    }
  }
}

/** Two pull requests numbered 42, a late one, an idle agent and a decision without answer here. */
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
  board.desktop.agents.push({ name: 'vigie', project: null, state: 'idle', fact: 'Rien en cours' });
}

const pendingMessage = {
  operation: 'op-pending',
  conversation: 'global',
  message: 'Où en est la migration ?',
  previous: 2,
};

/** A message the daemon has recorded but whose receipt never came back. */
async function unsettled(page: Page) {
  let tick = 0;
  // Each snapshot is later than the one before, so the open conversation is read again.
  const later = (b: Reading) => {
    adjust(b);
    b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
  };
  const rig = await open(page, later, true, true);
  seedMessages(rig.chat, 2);
  const { epoch } = rig.state;
  const message = { ...pendingMessage, epoch, previous: rig.chat.turns.at(-1)!.seq };
  rig.chat.handle({ message });
  await page.evaluate(
    ([key, text, pending]) => {
      localStorage.setItem(key + ':draft', text);
      localStorage.setItem(key + ':pending', pending);
    },
    [`fleet:dialogue:local:${epoch}:global`, message.message, JSON.stringify(message)],
  );
  return rig;
}

for (const [name, words, option, space, target] of [
  ['a mission', 'droits', /^MCP|Droits/, 'Flotte', /^mission:/],
  ['an owner PR', '#42 réécrire', /Réécrire le guide/, 'Mes PR', /^personal:atelier\/docs#42$/],
  ['a review', 'atelier/docs#42 relu', /Guide relu/, 'Reviews', /^reviews:atelier\/docs#42$/],
  ['an idle agent', 'vigie', /vigie/, 'Flotte', /^agent:\[null,"vigie"\]$/],
  ['an inert decision', 'zendesk', /./, 'Fil', /^question:/],
] as const)
  test(`T22 · S9 · the palette reaches ${name} and writes nothing`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, adjust, true, true);
    await page.keyboard.press('3');
    const before = await storage(page);
    const calls = journal(rig.chat);
    await find(page, words);
    const group = name.includes('mission')
      ? palette(page).getByRole('group', { name: 'Missions' }).getByRole('option').first()
      : name.includes('decision')
        ? palette(page).getByRole('group', { name: 'Décisions' }).getByRole('option').first()
        : entry(page, option);
    await group.click();
    await expect(palette(page)).toHaveCount(0);
    await expect(here(page)).toHaveAccessibleName(space);
    await expect.poll(() => focused(page)).toMatch(target);
    if (name.includes('decision')) {
      const card = page.locator('[data-part=priority]');
      await expect(card).toContainText('Zendesk');
      await expect(card.locator('[data-action=decide]')).toHaveCount(0);
    }
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await rig.refresh();
    expect(await storage(page)).toBe(before);
    onlyReads(calls);
  });

test('S9 · the two pull requests 42 stay apart', { tag: '@flow' }, async ({ page }) => {
  await open(page, adjust, true, true);
  await find(page, 'atelier/docs #42');
  const rows = palette(page).getByRole('group', { name: 'PR' }).getByRole('option');
  await expect(rows).toHaveText([
    'Réécrire le guideAtelier/Docs #42 · Mes PR',
    'Guide reluatelier/docs #42 · Reviews',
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
  ['decision', 'zendesk', 'Fil', (b: Reading) => (b.needsYou.questions.items = [])],
  ['agent', 'vigie', 'Flotte', (b: Reading) => (b.desktop.agents = [])],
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
    const option = palette(page).getByRole('option').first();
    await expect(option).toBeVisible();
    gone = true;
    // The list keeps still under the cursor while the page behind it refreshes.
    await expect.poll(() => after, { timeout: 15000 }).toBeGreaterThan(1);
    await expect(option).toBeVisible();
    await option.click();
    await expect(here(page)).toHaveAccessibleName(space);
    await expect(page.getByText('Absent du dernier relevé')).toBeInViewport();
    await expect(page.locator('h1:visible').first()).toBeFocused();
    await page.keyboard.press('3');
    await page.keyboard.press('1');
    await expect(page.getByText('Absent du dernier relevé')).toHaveCount(0);
  });

async function deferred(page: Page, rig: Rig) {
  const calls = journal(rig.chat);
  const before = await storage(page);
  await find(page, 'avec fleet');
  await page.keyboard.press('Enter');
  await expect(here(page)).toHaveAccessibleName('Avec Fleet');
  await expect(talk(page).getByText('Envoi à vérifier')).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toHaveValue(pendingMessage.message);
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
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toHaveValue('');
  expect(await storage(page)).not.toContain(pendingMessage.message);
  expect(calls.filter((q) => q.operation)).toHaveLength(1);
  expect(calls.filter((q) => q.message)).toEqual([]);
}

test('T22 · S9a · a pending message waits for a click', { tag: '@flow' }, async ({ page }) => {
  const rig = await unsettled(page);
  const calls = await deferred(page, rig);
  await talk(page).getByRole('button', { name: 'Vérifier l’envoi' }).click();
  await settled(page, calls);
});

for (const from of ['inside Avec Fleet', 'from another space'])
  test(`T22 · S9b · the key 2 checks a pending message, ${from}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await unsettled(page);
    const calls = await deferred(page, rig);
    if (from !== 'inside Avec Fleet') await page.keyboard.press('3');
    else await page.getByRole('main').focus();
    await page.keyboard.press('2');
    await settled(page, calls);
  });

test('C2 · an open general conversation keeps its mode', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, adjust, true, true);
  await page.keyboard.press('2');
  const message = page.getByRole('textbox', { name: 'Message à Fleet' });
  await message.fill('Brouillon en cours');
  await page.getByRole('main').focus();
  await find(page, 'avec fleet');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Avec Fleet' })).toBeFocused();
  await expect(message).toHaveValue('Brouillon en cours');
  // Not deferred: a message that loses its receipt is still checked without a click.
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
    const row = page.locator('[data-seq] summary').first();
    await row.focus();
    await page.keyboard.press('Control+k');
    const groups = palette(page).locator('[cmdk-group-heading]');
    await expect(groups).toHaveText(['Espaces', 'Décisions', 'Missions']);
    await expect(palette(page).getByRole('option', { name: 'Mes PR' }).locator('kbd')).toHaveText('P');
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
    await expect(selected).toHaveText(/^Fil/);
    await page.keyboard.press('ArrowDown');
    await expect(selected).toHaveText(/^Avec Fleet/);

    // While a word is being composed, Enter belongs to the input method.
    await box(page).dispatchEvent('keydown', { key: 'Enter', isComposing: true });
    await expect(palette(page)).toBeVisible();
    // A click beside it closes nothing, Escape does and gives the focus back.
    await page.mouse.click(3, 400);
    await expect(palette(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(palette(page)).toHaveCount(0);
    await expect(row).toBeFocused();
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
      const ink = await page.evaluate(() => getComputedStyle(document.body).color);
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
              filled: getComputedStyle(el).backgroundColor !== 'rgba(0, 0, 0, 0)',
              bar: bar.content === 'none' ? null : [bar.position, bar.width, bar.backgroundColor],
              text: range.getBoundingClientRect().left,
            };
          }),
        );
      const active = rows.filter((row) => row.active);
      const others = rows.filter((row) => !row.active);
      expect(active).toHaveLength(1);
      expect(others.length).toBeGreaterThan(3);
      expect(active[0]).toMatchObject({ outline: 'none', filled: true, bar: ['absolute', '2px', ink] });
      for (const row of others) {
        expect(row).toMatchObject({ outline: 'none', filled: false });
        expect(row.bar?.[2]).not.toBe(ink);
        expect(Math.abs(row.text - active[0].text)).toBeLessThanOrEqual(0.5);
      }
      // The border and the outline of the field touch and share the ink: one line of 2 px.
      const field = await box(page).evaluate((el) => {
        const s = getComputedStyle(el);
        return [
          s.borderTopColor,
          s.borderTopWidth,
          s.outlineColor,
          s.outlineWidth,
          s.outlineOffset,
          s.outlineStyle,
        ];
      });
      expect(field).toEqual([ink, '1px', ink, '1px', '0px', 'solid']);
    },
  );
