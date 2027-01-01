import { expect, test, type Locator, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import type { AgentMessage } from '../src/dialogue';
import type { OrderFact } from '../src/factory';
import { now, says } from './beside';
import { bars, pocket, small } from './phone';
import { caretAt, finish, places, poll, scrolls, today, visit } from './rig';
import { agent, checking, lineOf, read, ready, reviewing, sheet, title, worker, works } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

type Rig = Awaited<ReturnType<typeof read>>;
const minute = 60_000;
/** The talk beside its sheet, and the one that has the page. */
const forms = [[1440, 900], [390, 844]] as const;
const field = (page: Page) => agent(page).getByRole('textbox');
const talk = (page: Page) => agent(page).getByRole('region', { name: 'Échange avec Claude' });
const rows = (page: Page) => talk(page).locator('[data-target]');
const row = (page: Page, words: string | RegExp) => rows(page).filter({ hasText: words });
const newer = (page: Page) => agent(page).getByRole('status').getByRole('button');
const open = (page: Page) => agent(page).getByRole('button', { name: 'Échange', exact: true }).click();
/** What scrolls: the talk, or the page that it has on a phone. */
const scroller = (page: Page) => ((page.viewportSize()?.width ?? 0) < 900 ? sheet(page) : talk(page));
/** How far its last line goes under what stands at its foot. */
const under = (page: Page) =>
  talk(page).evaluate((el) => Math.round(el.querySelector('.order-thread')!.getBoundingClientRect().bottom - el.nextElementSibling!.getBoundingClientRect().top));
const atEnd = (page: Page, message?: string) => expect.poll(() => under(page), message).toBeLessThanOrEqual(0);
/** Where a line stands under what is over the talk. */
const from = async (page: Page, line: Locator) => {
  const over = await agent(page).getByRole('banner').or(agent(page).locator('.order-who')).first().evaluate((el) => el.getBoundingClientRect().bottom);
  return Math.round((await line.evaluate((el) => el.getBoundingClientRect().top)) - over);
};
const place = (line: Locator) => line.evaluate((el) => Math.round(el.getBoundingClientRect().top * 10) / 10);

/** What the owner wrote to its agent, and what became of it. */
const wrote = (rig: Rig, operation: string, message: string, own: Partial<AgentMessage> = {}) =>
  rig.chat.direct.push({
    ...{ seq: rig.chat.direct.length + 1, operation, mission: 'parent', thread: worker.id, generation: createHash('sha256').update(worker.id).digest('hex') },
    ...{ message, sent: now, received: null, answered: null, reply: null }, ...own,
  });
const long = 'Les filtres restent dans l’adresse de la page, et un lien partagé montre la même liste. '.repeat(3);
/** A talk that is longer than any window. */
async function talks(page: Page, one = ready(), count = 14) {
  const rig = await read(page, one);
  for (let n = 1; n <= count; n++) says(rig, worker.id, `Étape ${n}. ${long}`, now - (count + 1 - n) * 1000);
  await expect(agent(page)).toContainText(`Étape ${count}.`);
  await open(page);
  await expect(row(page, `Étape ${count}.`)).toBeInViewport();
  await atEnd(page, 'it opens on its last words');
  return rig;
}

const facts: OrderFact[] = [
  { kind: 'phase', by: 'owner', at: now - 890 * minute, phase: 'admitted' },
  { kind: 'plan', by: 'agent', at: now - 870 * minute, phase: 'building' },
  { kind: 'submit', by: 'agent', at: now - 845 * minute },
  { kind: 'pull', by: 'daemon', at: now - 844 * minute, phase: 'checking' },
  { kind: 'pull', by: 'daemon', at: now - 833 * minute, phase: 'reviewing' },
  { kind: 'review', by: 'daemon', at: now - 832 * minute, axis: 'logic', round: 1 },
  { kind: 'review_end', by: 'daemon', at: now - 64 * minute, axis: 'logic', round: 1, status: 'complete', blocking: 1, remarks: 0 },
  { kind: 'submit', by: 'agent', at: now - 46 * minute },
  { kind: 'review', by: 'daemon', at: now - 32 * minute, axis: 'logic', round: 2 },
];

for (const [width, height] of forms)
  test(`A work is told in one thread, by the hour, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { tally } = reviewing();
    const rig = await read(page, reviewing({ facts, tally: { ...tally, versions: 2 } }), {
      prepare: (chat) => void chat.stream.unshift({ thread: worker.id, id: 'task', source: 'task', at: now - 889 * minute, text: 'Revenir à la page demandée après la connexion.' }),
    });
    says(rig, worker.id, 'On revient à la page demandée.', now - 845 * minute + 2000);
    says(rig, worker.id, 'Je corrige le retour vers un autre site.', now - 62 * minute);
    wrote(rig, 'one', 'Garde les filtres.', { sent: now - 860 * minute, received: now - 860 * minute, answered: now - 859 * minute, reply: 'Ils sont gardés.' });
    wrote(rig, 'two', 'Et le tri ?', { sent: now - 20 * minute, received: now - 20 * minute });
    await open(page);
    await expect(rows(page)).toHaveText([
      'Ordre reçu hier, 17:55',
      'Mission, hier, 17:56 Revenir à la page demandée après la connexion.',
      'Plan remis · Code hier, 18:15',
      'Toi, hier, 18:25 Garde les filtres.',
      'Claude, hier, 18:26 Ils sont gardés.',
      'hier, 18:40 Version 1',
      'Claude, hier, 18:40 On revient à la page demandée.',
      'Contrôles verts, en relecture hier, 18:52',
      'Relecture de la logique, tour 1 : 1 objection grave 07:41',
      'Claude, 07:43 Je corrige le retour vers un autre site.',
      '07:59 Version 2',
      'Relecture de la logique lancée, tour 2 08:13',
      'Toi, 08:25 Et le tri ? Remis à l’agent',
      /^Claude, 08:43\s*Les trois corrections sont faites\./,
    ].map((line) => (typeof line === 'string' ? new RegExp(`^${line.replace(/[?.()]/g, '\\$&').replaceAll(' ', '\\s*')}$`) : line)));
    const signs = (words: string) => row(page, words).locator('[data-tone]').getAttribute('data-tone');
    await expect.poll(() => Promise.all(['Contrôles verts', '1 objection grave', 'lancée, tour 2'].map(signs))).toEqual(['success', 'destructive', 'next']);
    const version = talk(page).getByRole('heading', { name: 'Version 1' });
    const words = talk(page).getByText('On revient à la page demandée.');
    const apart = async () => (await words.boundingBox())!.y - (await version.boundingBox().then((box) => box!.y + box!.height));
    await expect.poll(apart, 'the words of a version stand right under it, which gives their hour').toBeLessThan(8);
    await expect(sheet(page).getByText('Contrôles verts, en relecture'), 'told once').toHaveCount(1);
  });

test('An order that no agent has any more still tells what happened', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready({ facts, threadId: undefined }), { subjects: [] });
  await open(page);
  const told = agent(page).getByRole('region', { name: /^Échange avec/ });
  await expect(told).toContainText('Version 1');
  await expect(told.locator('[data-target]')).toHaveCount(7);
  await expect(field(page)).toHaveCount(0);
});

test('A replacement agent has its own end and follows it as the field grows', { tag: '@flow' }, async ({ page }) => {
  let replaced = false;
  const rig = await read(page, ready(), {
    adjust({ desktop: { missions } }) {
      if (replaced) missions[0].members[0].generation = 'b'.repeat(64);
    },
  });
  for (let n = 1; n <= 14; n++) says(rig, worker.id, `Étape ${n}. ${long}`, now + n);
  await expect(agent(page)).toContainText('Étape 14.');
  await open(page);
  await atEnd(page);
  await scrolls(talk(page), 200);
  const old = await field(page).elementHandle();
  replaced = true;
  await poll(page);
  await expect.poll(() => old.evaluate((el) => el.isConnected)).toBe(false);
  await expect(row(page, 'Étape 14.')).toBeVisible();
  await atEnd(page);
  await field(page).fill('Ligne\n'.repeat(5));
  await atEnd(page);
});

test('T opens the whole talk and closes it, and stays a letter where one writes', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready());
  await expect(agent(page).getByRole('button', { name: 'Échange', exact: true })).toHaveAttribute('aria-keyshortcuts', 'T');
  await title(page).focus();
  await page.keyboard.press('t');
  await expect(talk(page)).toBeVisible();
  await expect(title(page), 'the keyboard stays where it was').toBeFocused();
  await field(page).focus();
  await page.keyboard.type('Tout est bon');
  await expect(field(page)).toHaveValue('Tout est bon');
  await expect(talk(page)).toBeVisible();
  await talk(page).focus();
  await page.keyboard.press('Shift+T');
  await expect(talk(page)).toHaveCount(0);
  await expect(agent(page).getByRole('region', { name: 'Ce que dit Claude' }), 'what had the keyboard keeps it').toBeFocused();
  await page.evaluate(() => localStorage.setItem('fleet:single-keys', 'off'));
  await page.reload();
  await places(page).getByRole('button', { name: /Corriger la redirection/ }).or(places(page).locator('[data-tab]').filter({ hasText: 'Corriger la redirection' })).first().click();
  await title(page).focus();
  await page.keyboard.press('t');
  await expect(talk(page)).toHaveCount(0);
});

for (const [width, height] of forms) {
  test(`A message sent from anywhere in its talk leads to the end, and its answer shows there, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await talks(page);
    for (const [i, words] of ['Garde aussi le tri', 'Et la page des équipes ?'].entries()) {
      await field(page).fill(words);
      await scrolls(scroller(page), 200);
      await expect.poll(() => under(page), 'they went up to read').toBeGreaterThan(400);
      await field(page).press('Enter');
      await expect(row(page, words)).toBeInViewport({ ratio: 1 });
      await atEnd(page);
      await expect(field(page)).toHaveValue('');
      await expect(field(page)).toBeFocused();
      await expect.poll(() => rig.chat.direct.length).toBe(i + 1);
      Object.assign(rig.chat.direct[i], { received: now, answered: now + i, reply: `C’est gardé, ${i + 1}.` });
      await expect(row(page, `C’est gardé, ${i + 1}.`)).toBeInViewport({ ratio: 1 });
      await atEnd(page, 'a short answer');
    }
  });

  test(`Who reads higher up stays there and is told of what came, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await talks(page);
    await scrolls(scroller(page), 600);
    const read = rows(page).filter({ visible: true }).filter({ hasText: 'Étape 5.' });
    const was = await place(read);
    await expect(newer(page)).toHaveCount(0);
    says(rig, worker.id, `Bonne nouvelle. ${long}`, now + 1);
    await expect(newer(page)).toHaveText('Un nouveau message');
    await expect.poll(() => place(read)).toBe(was);
    says(rig, worker.id, `Encore une. ${long.repeat(4)}`, now + 2);
    says(rig, worker.id, 'La dernière.', now + 3);
    await expect(newer(page)).toHaveText('3 nouveaux messages');
    await expect.poll(() => place(read)).toBe(was);

    await newer(page).click();
    await expect(row(page, 'Bonne nouvelle.')).toBeInViewport();
    const first = () => from(page, row(page, 'Bonne nouvelle.'));
    await expect.poll(first, 'the first of them, from its first line').toBeGreaterThanOrEqual(0);
    await expect.poll(first).toBeLessThan(40);
    await scrolls(scroller(page), 1e6);
    await expect(newer(page), 'all are read').toHaveCount(0);
    says(rig, worker.id, 'Une autre.', now + 4);
    await expect(row(page, 'Une autre.')).toBeInViewport({ ratio: 1 });
    await atEnd(page, 'back at the end, it is followed again');
  });

  test(`What happens moves nothing of what is read, even when that very line leaves, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { tally } = reviewing();
    const own = (more: OrderFact[]) => reviewing({ facts: [...facts, ...more], tally: { ...tally, versions: 2 } });
    const rig = await talks(page, own([]), 10);
    const [begun, over] = [row(page, 'lancée, tour 2'), scroller(page)];
    /** Its line is the first that shows. */
    const to = await begun.evaluate((el) => {
      const box = [el.closest('.order-notes')!, el.closest('[data-part=sheet]')!].find((one) => one.scrollHeight > one.clientHeight + 1 && getComputedStyle(one).overflowY !== 'visible')!;
      const edge = Math.max(box.getBoundingClientRect().top, document.querySelector('.order-who')!.getBoundingClientRect().bottom);
      return box.scrollTop + el.getBoundingClientRect().top - edge + 4;
    });
    await scrolls(over, to);
    const next = row(page, 'Étape 1.');
    await expect(next).toBeInViewport();
    const was = await place(next);
    await expect.poll(() => over.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    rig.chat.factory.orders = [own([{ kind: 'review_end', by: 'daemon', at: now - 5, axis: 'logic', round: 2, status: 'complete', blocking: 0, remarks: 2 }, { kind: 'wake', by: 'daemon', at: now - 4 }])];
    await expect(begun).toHaveCount(0);
    await expect(row(page, 'tour 2 : rien de bloquant, 2 remarques')).toHaveCount(1);
    await expect.poll(() => place(next)).toBe(was);
  });

  test(`A long answer is read from its first word, under what was asked, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await talks(page);
    await field(page).fill('Pourquoi ce choix ?');
    await field(page).press('Enter');
    const asked = row(page, 'Pourquoi ce choix ?');
    await expect(asked).toBeInViewport({ ratio: 1 });
    await atEnd(page);
    await expect.poll(() => rig.chat.direct.length).toBe(1);
    Object.assign(rig.chat.direct[0], { received: now, answered: now + 1, reply: Array.from({ length: 12 }, (_, n) => `Raison ${n + 1}. ${long}`).join('\n\n') });
    await expect(talk(page).getByText('Raison 1.')).toBeInViewport({ ratio: 1 });
    const top = () => from(page, asked);
    await expect.poll(top, 'what was asked is over it').toBeGreaterThanOrEqual(0);
    await expect.poll(top).toBeLessThan(40);
    await expect(newer(page), 'it shows').toHaveCount(0);

    const was = await place(asked);
    says(rig, worker.id, 'Et je continue.', now + 2);
    await expect(newer(page)).toHaveText('Un nouveau message');
    await expect.poll(() => place(asked), 'what comes next is told').toBe(was);
  });

  test(`A message begun outlives what comes, another work and a reload, and nothing moves under it, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await talks(page);
    await field(page).fill('Garde aussi le tri');
    await caretAt(field(page), 5);
    const holds = async (what: string) => {
      await expect(field(page), what).toHaveValue('Garde aussi le tri');
      await expect.poll(() => field(page).evaluate((el: HTMLTextAreaElement) => el.selectionStart), what).toBe(5);
      await expect(field(page), what).toBeFocused();
    };
    const box = await field(page).boundingBox();
    says(rig, worker.id, `Pendant ce temps. ${long}`, now + 1);
    await expect(row(page, 'Pendant ce temps.')).toBeInViewport();
    await holds('a new message');
    await expect.poll(() => field(page).boundingBox(), 'its field stays under the hand').toEqual(box);
    await atEnd(page);

    await today(page).click();
    await expect(sheet(page)).toHaveCount(0);
    await places(page).locator('[data-tab]').filter({ hasText: 'Corriger la redirection' }).click();
    await holds('another work');
    await atEnd(page, 'where it was read');

    await page.reload();
    await visit(page, 'Usine');
    await lineOf(page, 'redirection').click();
    await expect(field(page), 'a reload').toBeVisible();
    await expect(field(page), 'a reload').toHaveValue('Garde aussi le tri');
  });

  test(`Its end stays over a field that grows, and who reads higher up is not moved by it, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await talks(page);
    await field(page).focus();
    for (let n = 1; n < 6; n++) {
      await page.keyboard.type(`Ligne ${n}`);
      await page.keyboard.press('Shift+Enter');
      await atEnd(page, `${n + 1} lines`);
    }
    await scrolls(scroller(page), 600);
    const read = row(page, 'Étape 5.');
    const was = await place(read);
    await page.keyboard.type('Encore');
    for (let n = 0; n < 5; n++) await page.keyboard.press('Shift+Enter');
    await expect(field(page)).toHaveValue(/Encore\n{5}$/);
    await expect.poll(() => place(read)).toBe(was);
    await expect(newer(page), 'nothing came').toHaveCount(0);
  });
}

test.describe('on a phone', () => {
  test.use({ ...small, isMobile: true, hasTouch: true });

  /** Android shortens the page by the height of its keyboard, which stands over the bar of gestures too. */
  const type = async (page: Page, height: number) => {
    await bars(page, { top: 32, bottom: 0 });
    await page.setViewportSize({ width: 360, height });
  };

  test('The end of a talk stays over the keyboard, and a message sent with it shows there', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await bars(page);
    const rig = await talks(page);
    await field(page).tap();
    await type(page, 456);
    await atEnd(page, 'over the keyboard');
    await expect(talk(page).getByText('Étape 14.')).toBeVisible();
    await field(page).fill('Garde aussi le tri');
    await agent(page).getByRole('button', { name: 'Envoyer' }).tap();
    await expect(row(page, 'Garde aussi le tri')).toBeInViewport({ ratio: 1 });
    await atEnd(page);
    await expect(field(page), 'they go on writing').toBeFocused();
    await expect.poll(() => rig.chat.direct.length).toBe(1);
    Object.assign(rig.chat.direct[0], { received: now, answered: now + 1, reply: 'Le tri est gardé.' });
    await expect(row(page, 'Le tri est gardé.')).toBeInViewport({ ratio: 1 });
    await atEnd(page);
    await type(page, 780);
    await atEnd(page, 'once the keyboard has gone');
  });

  test('Who reads higher up stays there as the keyboard comes, and a touch on what came leaves it closed', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await bars(page);
    const rig = await talks(page);
    await scrolls(sheet(page), 600);
    const read = row(page, 'Étape 5.');
    const was = await place(read);
    await type(page, 456);
    await expect.poll(() => place(read)).toBe(was);
    await type(page, 780);
    says(rig, worker.id, 'Bonne nouvelle.', now + 1);
    await expect(newer(page)).toHaveText('Un nouveau message');
    await expect.poll(async () => (await newer(page).boundingBox())!.height, 'as high as a finger').toBeGreaterThanOrEqual(44);
    await expect(async () => {
      if (await newer(page).count()) await newer(page).tap();
      await expect(newer(page)).toHaveCount(0, { timeout: 500 });
    }).toPass();
    await expect(row(page, 'Bonne nouvelle.')).toBeInViewport({ ratio: 1 });
    await expect(field(page)).not.toBeFocused();
  });
});

test('What was said before stands where words are missing, and comes there without moving what is read', { tag: '@flow' }, async ({ page }) => {
  const order = checking({ facts: [{ kind: 'plan', by: 'agent', at: now - 200 * minute }] });
  const rig = await works(page, [order]);
  for (let n = 1; n <= 75; n++) says(rig, worker.id, `Mot ${n}.`, now - (100 - n) * minute);
  wrote(rig, 'one', 'Au tout début.', { sent: now - 150 * minute, received: now - 150 * minute });
  await visit(page, 'Usine');
  await lineOf(page, order.id).click();
  await open(page);
  const before = talk(page).getByRole('button', { name: 'Messages précédents' });
  await expect(row(page, 'Mot 75.')).toBeInViewport();
  const all = () => talk(page).locator('[data-target], button').evaluateAll((lines) => lines.map((line) => line.textContent!.replace(/^.*\d\d:\d\d/, '').trim()));
  await expect.poll(async () => (await all()).slice(0, 4), 'after the first message, which was read').toEqual(['', 'Au tout début.Remis à l’agent', 'Messages précédents', 'Mot 16.']);
  await before.scrollIntoViewIfNeeded();
  await before.focus();
  const read17 = row(page, 'Mot 17.');
  const was = await place(read17);
  await page.keyboard.press('Enter');
  await expect(row(page, 'Mot 1.')).toHaveCount(1);
  await expect.poll(() => place(read17)).toBe(was);
  await expect(before).toHaveCount(0);
});

test('What comes at the end rises there, at once with less motion, and nothing else moves', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const rig = await talks(page);
  /** Each move of the talk is held at its start, where it can be read. */
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...how) {
      const move = animate.apply(this, how);
      if (this.closest('.order-margin')) move.pause();
      return move;
    };
  });
  const moves = () =>
    agent(page).evaluate((el) =>
      el.getAnimations({ subtree: true }).flatMap(({ effect }) => {
        if (!(effect instanceof KeyframeEffect) || effect.getComputedTiming().endTime === Infinity) return [];
        const [{ opacity, translate }] = effect.getKeyframes();
        return [[effect.target?.closest('[data-target], [role=status]')?.textContent?.replace(/^.*\d\d:\d\d/, '').slice(0, 15), opacity, translate, effect.getComputedTiming().duration]];
      }),
    );
  says(rig, worker.id, 'Une bonne nouvelle.', now + 1);
  await expect(row(page, 'Une bonne nouvelle.')).toBeInViewport();
  await expect.poll(moves).toEqual([['Une bonne nouve', '0', '0px 8px', 180], ['Une bonne nouve', '0', '0px 8px', 180]]);
  await atEnd(page, 'the talk stands there already');
  await finish(page);
  await scrolls(talk(page), 600);
  says(rig, worker.id, 'Et une autre.', now + 2);
  await expect(newer(page)).toBeVisible();
  await expect.poll(moves, 'only what tells of it').toEqual([['Un nouveau mess', undefined, '0px 8px', 180]]);
  await finish(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await scrolls(talk(page), 1e6);
  says(rig, worker.id, 'La dernière.', now + 3);
  await expect(row(page, 'La dernière.')).toBeInViewport();
  await expect.poll(() => moves()).toEqual([]);
});

test('A short reply releases its question before further messages arrive', { tag: '@flow' }, async ({ page }) => {
  const rig = await talks(page);
  await field(page).fill('Et demain ?');
  await field(page).press('Enter');
  await expect.poll(() => rig.chat.direct.length).toBe(1);
  Object.assign(rig.chat.direct[0], { received: now, answered: now + 1, reply: 'Oui.' });
  await expect(row(page, 'Oui.')).toBeInViewport();
  await atEnd(page);
  for (let i = 1; i <= 3; i++) {
    says(rig, worker.id, `Suite ${i}. ${long}`, now + 1 + i);
    await poll(page);
    await expect(row(page, `Suite ${i}.`)).toBeVisible();
    await atEnd(page);
  }
});

test('A long answer that arrives after a later event opens on its first line', { tag: '@flow' }, async ({ page }) => {
  const rig = await talks(page, ready({ facts: [{ kind: 'wake', at: now + 5, by: 'daemon' }] }));
  await expect(row(page, 'Agent réveillé')).toBeInViewport();
  says(rig, worker.id, 'En détail. ' + long.repeat(8), now + 1);
  await expect(row(page, 'En détail.')).toBeInViewport();
  await expect.poll(() => from(page, row(page, 'En détail.'))).toBeGreaterThanOrEqual(0);
  await expect.poll(() => from(page, row(page, 'En détail.'))).toBeLessThan(60);
  await expect.poll(() => under(page)).toBeGreaterThan(0);
});

test('A first message taller than the empty thread opens at the top', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, ready({ facts: [] }), { subjects: [{ ...worker, said: undefined }] });
  await open(page);
  await expect(field(page)).toBeEditable();
  await expect(rows(page)).toHaveCount(0);
  says(rig, worker.id, 'En détail. ' + long.repeat(8), now + 1);
  await expect(row(page, 'En détail.')).toBeInViewport();
  await expect.poll(() => from(page, row(page, 'En détail.'))).toBeGreaterThanOrEqual(0);
  await expect.poll(() => from(page, row(page, 'En détail.'))).toBeLessThan(60);
  await expect.poll(() => under(page)).toBeGreaterThan(0);
});

test('Messages from the same hour count separately, even across readings', { tag: '@flow' }, async ({ page }) => {
  const rig = await talks(page);
  await scrolls(talk(page), 600);
  says(rig, worker.id, 'Une précision.', now - 1000);
  await expect(row(page, 'Une précision.')).toBeVisible();
  await expect(newer(page)).toHaveText('Un nouveau message');
  says(rig, worker.id, 'Un détail.', now - 2000);
  await expect(newer(page)).toHaveText('2 nouveaux messages');
});

test('The thread follows its end in both directions as a phone turns', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  const rig = await talks(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await atEnd(page);
  says(rig, worker.id, 'Après la rotation.', now + 1);
  await expect(row(page, 'Après la rotation.')).toBeVisible();
  await atEnd(page);
  await page.setViewportSize({ width: 844, height: 390 });
  await atEnd(page);
  await expect(title(page)).toBeInViewport();
});

test('A late first reading of the order opens on its latest facts', { tag: '@flow' }, async ({ page }) => {
  const order = ready({ facts: Array.from({ length: 32 }, (_, i) => ({ kind: 'wake', at: now + i, by: 'daemon' })) });
  const rig = await works(page, [order]);
  rig.chat.factory.slow = order.id;
  await visit(page, 'Usine');
  await lineOf(page, order.id).click();
  await open(page);
  await expect(row(page, 'Les trois corrections')).toBeVisible();
  await expect(row(page, 'Agent réveillé')).toHaveCount(0);
  rig.chat.factory.slow = undefined;
  await expect(row(page, 'Agent réveillé')).toHaveCount(32);
  await atEnd(page);
});

test('A taller view clears the count as soon as the new message shows', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 720 });
  const rig = await talks(page);
  const el = talk(page);
  await scrolls(el, await el.evaluate((el) => el.scrollTop - 140));
  says(rig, worker.id, 'Voici la suite. ' + long.repeat(8), now + 1);
  await expect(newer(page)).toHaveText('Un nouveau message');
  const held = rig.holdRequest('agent-stream');
  await page.setViewportSize({ width: 1440, height: 1150 });
  await expect(row(page, 'Voici la suite.')).toBeInViewport();
  await expect.poll(() => under(page)).toBeGreaterThan(0);
  await expect(newer(page)).toHaveCount(0);
  held.pass();
});

test('A first reading that succeeds on retry opens on the latest message', { tag: '@flow' }, async ({ page }) => {
  const rig = await works(page, [ready()]);
  await visit(page, 'Usine');
  const held = rig.holdRequest('agent-history');
  const stream = rig.holdRequest('agent-stream');
  await lineOf(page, 'redirection').click();
  await open(page);
  await expect.poll(held.waiting).toBe(true);
  await expect.poll(stream.waiting).toBe(true);
  for (let n = 1; n <= 14; n++) says(rig, worker.id, `Étape ${n}. ${long}`, now + n);
  held.pass();
  stream.release('timeout');
  await expect(agent(page)).toContainText('Son dernier message n’a pas pu être lu.');
  await expect(row(page, 'Étape 14.')).toBeVisible();
  await atEnd(page);
});

test('Turning a phone with the exchange open keeps a higher reading place and the latest sheet scroll', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  await talks(page);
  await scrolls(sheet(page), 260);
  await scrolls(talk(page), 320);
  const read = await rows(page).evaluateAll((all) => {
    const top = all[0]!.closest('.order-notes')!.getBoundingClientRect().top;
    return all.find((el) => el.getBoundingClientRect().bottom > top + 8)?.textContent?.match(/Étape \d+\./)?.[0];
  });
  expect(read).toBeTruthy();

  // Landscape -> portrait: stays near the read message instead of jumping to the end.
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(row(page, read!)).toBeInViewport();
  await expect.poll(() => under(page), 'stays above the end in portrait').toBeGreaterThan(20);

  // Portrait -> landscape: stays near the read message, and restores the latest sheet scroll (260).
  await page.setViewportSize({ width: 844, height: 390 });
  await expect(row(page, read!)).toBeInViewport();
  await expect.poll(() => under(page), 'stays above the end in landscape').toBeGreaterThan(20);
  await expect.poll(() => sheet(page).evaluate((el) => el.scrollTop)).toBeGreaterThanOrEqual(200);

  // Scroll sheet further in landscape, turn twice: the newer sheet scroll wins over the older one.
  await scrolls(sheet(page), 520);
  const target = await sheet(page).evaluate((el) => el.scrollTop);
  expect(target).toBeGreaterThan(350);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.setViewportSize({ width: 844, height: 390 });
  await expect.poll(() => sheet(page).evaluate((el) => el.scrollTop)).toBeGreaterThanOrEqual(target - 20);
});

test('Turning a phone after a press at the end of the exchange keeps what was read, and not what came since', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  const rig = await talks(page);
  says(rig, worker.id, 'La preuve est dans https://example.com/preuve ici.', now);
  await poll(page);
  const proof = row(page, 'La preuve est dans');
  await expect(proof).toBeInViewport();
  await proof.getByRole('link').or(proof.getByRole('button')).first().evaluate((link: HTMLElement) => link.click());
  says(rig, worker.id, `La suite. ${long} ${long} ${long} ${long} ${long} ${long}`, now + 1);
  await poll(page);
  await expect(row(page, 'La suite.')).toHaveCount(1);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(proof).toBeInViewport();
  await expect.poll(() => under(page), 'it stays above the end').toBeGreaterThan(20);
});

test('A message from another agent counts among new messages under what is read', { tag: '@flow' }, async ({ page }) => {
  const rig = await talks(page);
  await scrolls(talk(page), 600);
  rig.chat.stream.push({ thread: worker.id, id: 'peer-1', source: 'incoming', at: now + 1, text: 'Le correctif est vérifié.' });
  await expect(row(page, 'Le correctif est vérifié.')).toBeVisible();
  await expect(newer(page)).toHaveText('Un nouveau message');
});

test('When both direct history and stream have older pages, Messages précédents precedes both', { tag: '@flow' }, async ({ page }) => {
  const order = checking({ facts: [{ kind: 'plan', by: 'agent', at: now - 200 * minute }] });
  const rig = await works(page, [order]);
  for (let n = 1; n <= 25; n++) {
    const at = now - (175 - n * 5) * minute;
    wrote(rig, `d${n}`, `Direct ${n}.`, { sent: at, received: at });
  }
  for (let n = 1; n <= 75; n++) says(rig, worker.id, `Mot ${n}.`, now - (100 - n) * minute);
  await visit(page, 'Usine');
  await lineOf(page, order.id).click();
  await open(page);
  const before = talk(page).getByRole('button', { name: 'Messages précédents' });
  await expect(before).toBeAttached();
  const all = () => talk(page).locator('[data-target], button').evaluateAll((lines) => lines.map((line) => line.textContent!.replace(/^.*\d\d:\d\d/, '').trim()));
  await expect.poll(async () => (await all()).slice(0, 3), 'precedes the earliest loaded direct message').toEqual(['', 'Messages précédents', 'Direct 6.Remis à l’agent']);
  await before.scrollIntoViewIfNeeded();
  await before.click();
  await expect(row(page, 'Direct 1.')).toHaveCount(1);
  await expect(row(page, 'Mot 1.')).toHaveCount(1);
  await expect(before).toHaveCount(0);
});
