import { expect, test, type Page } from '@playwright/test';
import { cause, day, night, now, portal, search } from './beside';
import { order } from './factory';
import { enlarge, goBack, pocket, small, unfit } from './phone';
import {
  here,
  journal,
  machine,
  poll,
  scrolls,
  seedMessages,
  visit,
} from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const minute = 60_000;
const field = (page: Page) => page.locator('#main-pane [data-part=composer] textarea');
const transcript = (page: Page) => page.locator('#main-pane [data-part=transcript]');
const today = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui', exact: true });

async function start(page: Page, { seeded = 12, pending = false, skills = false } = {}) {
  const base = night();
  const dark = order('dark', 'reviewing', now, { title: 'Thème sombre', threadId: 't-dark' });
  const exporter = order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' });
  const rig = await day(page, {
    subjects: [
      { ...portal, state: 'working' },
      { ...search },
      { ...portal, id: 't-dark', agent: 'Zora', slug: 'dark', state: 'working' },
      { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working' },
    ],
    asks: [{ ...cause, minutes: 45 }],
    moved: base.moved,
    decided: {
      proposals: 1,
      items: [
        {
          id: 'dec-1',
          at: new Date(now - 30 * minute).toISOString(),
          by: 'chief',
          thread: 't2',
          asker: 'portail/filtres-de-recherche',
          question: 'Garder l’ordre des colonnes ?',
          answer: 'Oui.',
          why: null,
        },
      ],
    },
    today: true,
    adjust(board) {
      if (skills) board.desktop.skills = true;
      board.prs = {
        total: 1,
        read: 1,
        readAt: new Date(now - 2 * minute).toISOString(),
        groups: [
          {
            key: 'merge',
            items: [
              {
                repo: 'atelier/portail',
                number: 42,
                title: 'Corriger le tri',
                head: 'fix/tri',
                fact: 'Prêt à fusionner',
                forYou: true,
                updatedAt: new Date(now - 5 * minute).toISOString(),
              },
            ],
          },
        ],
        requests: [{ repo: 'atelier/docs', number: 17, title: 'Corriger les exemples', author: 'lea' }],
      };
    },
    prepare(chat) {
      Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        projects: ['portail'],
        orders: [dark, exporter],
      });
      seedMessages(chat, seeded);
      if (pending) {
        chat.turns.push({
          operation: 'op-live',
          conversation: 'global',
          previous: seeded,
          seq: seeded + 1,
          message: 'Où en est la CI ?',
          recipient: 'chief',
          sent: now - minute,
          state: 'pending',
          reply: null,
          finished: null,
        });
      }
    },
  });
  const calls = journal(rig.chat);
  return { ...rig, calls };
}

test('One mounted Conversation survives Aujourd’hui, Usine, order, PR sheet, Ce qu’il fait pour toi, Machine and back without extra reads or double sends', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const { calls, holdRequest } = await start(page, { seeded: 24, pending: true });
  const main = page.locator('#main-pane main');
  await expect(main).toContainText('Tour 23');

  // Queue two messages while a reply is pending.
  const opWait = holdRequest('operation');
  await field(page).fill('Et préviens-moi si elle recasse.');
  await field(page).press('Enter');
  await field(page).fill('Garde docs pour demain.');
  await field(page).press('Enter');
  await expect(page.locator('#main-pane')).toContainText('Deux messages partiront ensuite.');
  await expect.poll(opWait.waiting).toBe(true);

  // Attach a file and write a draft with the caret in the middle (index 7).
  await page.locator('#main-pane input[type=file]').setInputFiles({
    name: 'notes.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('hello'),
  });
  await expect(page.locator('#main-pane [data-part=attachment-chip]')).toContainText('notes.txt');
  await field(page).fill('Bonjour le Chief');
  await field(page).evaluate((el: HTMLTextAreaElement) => {
    el.focus();
    el.setSelectionRange(7, 7);
    el.dispatchEvent(new Event('select'));
  });
  expect(await field(page).evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);

  // Scroll up to a specific reading place in the conversation right before leaving Aujourd'hui.
  await scrolls(main, 400);
  const readAt = await main.evaluate((el) => el.scrollTop);
  expect(readAt).toBeGreaterThan(300);
  const readingTurn = await main.evaluate((el) => {
    const top = el.getBoundingClientRect().top;
    const hit = [...el.querySelectorAll<HTMLElement>('[data-part=message]')].find(
      (msg) => msg.getBoundingClientRect().bottom > top + 8,
    );
    return hit?.getAttribute('data-turn-seq');
  });
  expect(readingTurn).toBeTruthy();

  // Freeze baseline RPC counts before navigating through every space.
  const convReadsBefore = calls.filter((q) => q.conversation).length;
  const sendsBefore = calls.filter((q) => q.message).length;

  // 1. Usine (list)
  await visit(page, 'Usine');
  await expect(page.getByRole('list', { name: 'Ordres' })).toBeVisible();
  // 2. An order (work sheet)
  await page.getByRole('list', { name: 'Ordres' }).getByRole('button', { name: /Thème sombre/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  // 3. A colleague review sheet
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toBeVisible();
  // 4. Ce qu'il fait pour toi (via palette) -> exact scrollTop preserved across all same-width views.
  await page.keyboard.press('Control+k');
  await page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox').fill('Ce qu’il fait');
  await page.keyboard.press('Enter');
  await expect(page.locator('[data-part=chief-page] h1')).toHaveText('Ce qu’il fait pour toi');
  await expect.poll(() => main.evaluate((el, at) => Math.abs(el.scrollTop - at), readAt)).toBeLessThanOrEqual(2);
  // 5. Machine
  await page.getByRole('button', { name: /^Machine : / }).click();
  await page.getByRole('menuitem', { name: /^Ce poste/ }).click();
  await expect(page.locator('[data-part=machine]')).toBeVisible();
  // 6. Back to Aujourd'hui
  await visit(page, 'Aujourd’hui');
  await expect(today(page)).toBeVisible();

  // Everything survived intact: draft, caret, attachment, 2 queued messages, reading place.
  await expect(field(page)).toHaveValue('Bonjour le Chief');
  expect(await field(page).evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);
  await expect(page.locator('#main-pane [data-part=attachment-chip]')).toContainText('notes.txt');
  await expect(page.locator('#main-pane')).toContainText('Deux messages partiront ensuite.');
  await expect(main.locator(`[data-part=message][data-turn-seq="${readingTurn}"]`)).toBeInViewport();

  // Zero extra conversation reads were asked by changing views, and nothing was sent twice.
  expect(calls.filter((q) => q.conversation).length).toBe(convReadsBefore);
  expect(calls.filter((q) => q.message).length).toBe(sendsBefore);
  opWait.pass();
});

test('Readable left-page width rule holds to the exact pixel on both sides of each edge', { tag: '@flow' }, async ({ page }) => {
  await start(page);

  // Aujourd'hui, Machine, Ce qu'il fait pour toi: beside at >= 900 px (or >= 640 px when height <= 560 px).
  const checkSheetEdge = async (name: string) => {
    await page.setViewportSize({ width: 900, height: 700 });
    await expect(transcript(page), `${name} at 900x700`).toBeVisible();
    const [left900, right900] = await Promise.all([
      page.locator('#day-pane').boundingBox(),
      page.locator('#main-pane').boundingBox(),
    ]);
    expect(left900!.width, `${name} left width at 900`).toBeGreaterThanOrEqual(590);
    expect(left900!.x + left900!.width, `${name} side-by-side at 900`).toBeLessThanOrEqual(right900!.x + 1);

    await page.setViewportSize({ width: 899, height: 700 });
    await expect(transcript(page), `${name} at 899x700`).toBeHidden();
    await expect(page.locator('#main-pane [data-part=open-exchange]'), `${name} Échange at 899x700`).toBeVisible();

    await page.setViewportSize({ width: 640, height: 390 });
    await expect(transcript(page), `${name} at 640x390`).toBeVisible();
    await page.setViewportSize({ width: 639, height: 390 });
    await expect(transcript(page), `${name} at 639x390`).toBeHidden();
    await expect(page.locator('#main-pane [data-part=open-exchange]'), `${name} Échange at 639x390`).toBeVisible();
  };

  await checkSheetEdge('Aujourd’hui');

  await page.setViewportSize({ width: 1280, height: 700 });
  await machine(page);
  await checkSheetEdge('Machine');

  await page.setViewportSize({ width: 1280, height: 700 });
  await page.locator('[data-part=open-chief-page]').click();
  await expect(page.locator('[data-part=chief-page] h1')).toHaveText('Ce qu’il fait pour toi');
  await checkSheetEdge('Ce qu’il fait pour toi');

  // Usine (orders list): beside at >= 1200 px, under at 1199 px, hidden when an order opens.
  await visit(page, 'Usine');
  await page.setViewportSize({ width: 1200, height: 700 });
  await expect(transcript(page), 'Usine at 1200x700').toBeVisible();
  const [fac1200, chief1200] = await Promise.all([
    page.locator('#factory-pane').boundingBox(),
    page.locator('#main-pane').boundingBox(),
  ]);
  expect(fac1200!.width).toBeGreaterThanOrEqual(800);
  expect(fac1200!.x + fac1200!.width).toBeLessThanOrEqual(chief1200!.x + 1);

  await page.setViewportSize({ width: 1199, height: 700 });
  await expect(transcript(page), 'Usine at 1199x700').toBeHidden();

  await page.setViewportSize({ width: 1280, height: 700 });
  await page.getByRole('list', { name: 'Ordres' }).getByRole('button', { name: /Thème sombre/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await expect(transcript(page), 'Order sheet hides talk').toBeHidden();
});

test('Writing keeps every letter and mid-text caret across polls without jumping', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { seeded: 4 });
  const input = field(page);
  await input.click();
  await input.pressSequentially('Bonjour monde');
  await expect(input).toHaveValue('Bonjour monde');

  // Move caret between "Bonjour" and " monde" (index 7), poll, then keep typing.
  await input.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(7, 7));
  await poll(page);
  await input.pressSequentially(' tout le');
  await expect(input).toHaveValue('Bonjour tout le monde');
  expect(await input.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([15, 15]);
});

test.describe('Phone', () => {
  test.use(small);

  test('Foot of the day never covers a pressable row at 320 px, 200% text, sideways or with keyboard open, and field stays >= 16 px', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { seeded: 6 });

    const checkNoCover = async (label: string, width: number, height: number) => {
      await page.setViewportSize({ width, height });
      await expect(today(page)).toBeVisible();
      const fontSize = await field(page).evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
      expect(fontSize, `${label} fontSize >= 16`).toBeGreaterThanOrEqual(16);

      const [dayBox, footBox] = await Promise.all([
        page.locator('#day-pane').boundingBox(),
        page.locator('#main-pane').boundingBox(),
      ]);
      expect(dayBox, `${label} dayBox`).not.toBeNull();
      expect(footBox, `${label} footBox`).not.toBeNull();
      const isBeside = width >= 900 || (width >= 640 && height <= 560);
      if (isBeside) {
        expect(dayBox!.x + dayBox!.width, `${label} side by side`).toBeLessThanOrEqual(footBox!.x + 1);
      } else {
        expect(dayBox!.y + dayBox!.height, `${label} day above foot`).toBeLessThanOrEqual(footBox!.y + 1);
      }

      // Last pressable work row scrolls cleanly into view without being covered by the Chief foot.
      const lastRow = today(page).locator('.work').last();
      if (!isBeside && (await lastRow.count())) {
        /** The room of the day can still follow the new size of the window. */
        await expect(async () => {
          await lastRow.scrollIntoViewIfNeeded();
          const rowBox = (await lastRow.boundingBox())!;
          const foot = (await page.locator('#main-pane').boundingBox())!;
          expect(rowBox.y + rowBox.height, `${label} last row above foot`).toBeLessThanOrEqual(foot.y + 1);
        }).toPass({ timeout: 5000 });
      }

      // Composer itself does not overflow horizontally.
      const composerOverflow = await page.locator('#main-pane [data-part=composer]').evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(composerOverflow, `${label} composer overflow`).toBeLessThanOrEqual(1);
    };

    await checkNoCover('320x568', 320, 568);
    await checkNoCover('sideways 844x390', 844, 390);
    await checkNoCover('narrow sideways 568x320', 568, 320);

    // Keyboard open at 320x300 and 360x380.
    await page.setViewportSize({ width: 360, height: 780 });
    await field(page).tap();
    await checkNoCover('keyboard 360x380', 360, 380);
    await checkNoCover('keyboard 320x300', 320, 300);

    // 320 px with 200% text.
    await page.setViewportSize({ width: 320, height: 640 });
    await enlarge(page, 2);
    await checkNoCover('320x640 at 200%', 320, 640);
    expect(await unfit(page)).toEqual([]);
  });

  test('Foot with attached file, multi-line draft and alert never covers a pressable row', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { seeded: 6, pending: true });

    // Attach a file, queue a message (renders foot-line notice), and write a 3-line draft.
    await page.locator('#main-pane input[type=file]').setInputFiles({
      name: 'capture.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('données'),
    });
    await expect(page.locator('#main-pane [data-part=attachment-chip]')).toContainText('capture.txt');
    await field(page).fill('Première ligne\nDeuxième ligne\nTroisième ligne');

    for (const [label, width, height] of [
      ['360x780 tall foot', 360, 780],
      ['320x568 tall foot', 320, 568],
      ['sideways 844x390 tall foot', 844, 390],
    ] as const) {
      await page.setViewportSize({ width, height });
      await expect(today(page)).toBeVisible();
      const [dayBox, footBox] = await Promise.all([
        page.locator('#day-pane').boundingBox(),
        page.locator('#main-pane').boundingBox(),
      ]);
      const isBeside = width >= 900 || (width >= 640 && height <= 560);
      if (!isBeside) {
        expect(dayBox!.y + dayBox!.height, `${label} day above foot`).toBeLessThanOrEqual(footBox!.y + 1);
        const lastRow = today(page).locator('.work').last();
        if (await lastRow.count()) {
          await lastRow.scrollIntoViewIfNeeded();
          const rowBox = (await lastRow.boundingBox())!;
          expect(rowBox.y + rowBox.height, `${label} last row above foot`).toBeLessThanOrEqual(footBox!.y + 1);
        }
      }
    }
  });

  test('Échange opens and closes keeping the day in place, slash list shows unclipped, and Back closes / -> keyboard -> Échange', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const rig = await start(page, { seeded: 16, skills: true });

    // 1. On a standard phone width (390px), the « Échange » button renders its whole label without truncation.
    await page.setViewportSize({ width: 390, height: 844 });
    const exchangeBtn = page.locator('#main-pane [data-part=open-exchange]');
    await expect(exchangeBtn).toBeVisible();
    const truncated = await exchangeBtn.evaluate((el) => {
      const span = el.querySelector('span');
      const target = span ?? el;
      return target.scrollWidth > target.clientWidth + 1;
    });
    expect(truncated, 'Échange label must not truncate at 390px').toBe(false);
    await page.setViewportSize({ width: 360, height: 780 });

    // 2. Typing `/` directly in the foot of Aujourd'hui shows the completion list unclipped above the field.
    await field(page).tap();
    await page.keyboard.type('/');
    const completion = page.locator('[data-part=completion]');
    await expect(completion).toBeVisible();
    const [compBox, formBox] = await Promise.all([
      completion.boundingBox(),
      page.locator('#main-pane .composer-box').boundingBox(),
    ]);
    expect(compBox!.height).toBeGreaterThan(40);
    expect(compBox!.y).toBeGreaterThanOrEqual(0);
    expect(compBox!.y + compBox!.height).toBeLessThanOrEqual(formBox!.y + 1);
    const hitInList = await page.evaluate(({ x, y }) => !!document.elementFromPoint(x, y)?.closest('[data-part=completion]'), {
      x: compBox!.x + compBox!.width / 2,
      y: compBox!.y + 12,
    });
    expect(hitInList, 'slash completion list is not clipped by #main-pane').toBe(true);
    await goBack(page);
    await expect(completion).toHaveCount(0);
    await field(page).fill('');
    await field(page).evaluate((el) => el.blur());

    // 2. Scroll the day down, open Échange, verify the day stays mounted and inert, and test Back order: / -> keyboard -> Échange.
    const dayScroller = today(page);
    await scrolls(dayScroller, 140);
    const savedTop = await dayScroller.evaluate((el) => el.scrollTop);
    expect(savedTop).toBeGreaterThan(0);

    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(transcript(page)).toBeVisible();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('#day-pane')).toHaveAttribute('inert', '');

    // While Échange covers the day, the hidden decision stays idle (no background decision reads).
    const decisionReadsBefore = rig.calls.filter((q) => q.decision).length;
    await poll(page);
    expect(rig.calls.filter((q) => q.decision).length).toBe(decisionReadsBefore);

    // Open soft keyboard inside Échange and send a message: it must stay inside Échange (not jump to Fleet).
    await field(page).tap();
    await field(page).fill('Point rapide depuis Échange');
    await page.locator('#main-pane').getByRole('button', { name: 'Envoyer' }).tap();
    await expect(transcript(page)).toContainText('Point rapide depuis Échange');
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');

    // Open soft keyboard inside Échange and type `/`.
    await field(page).tap();
    await page.setViewportSize({ width: 360, height: 420 });
    await page.keyboard.type('/');
    await expect(completion).toBeVisible();
    const kbCompBox = (await completion.boundingBox())!;
    expect(kbCompBox.y).toBeGreaterThanOrEqual(0);
    expect(kbCompBox.y + kbCompBox.height).toBeLessThanOrEqual(420);

    // Back #1: closes `/` list, keeps `/` in field, keeps focus (keyboard open) and Échange open.
    await goBack(page);
    await expect(completion).toHaveCount(0);
    await expect(field(page)).toHaveValue('/');
    await expect(field(page)).toBeFocused();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

    // System closes keyboard (Android consumes Back at the OS level before webView.goBack()), keeping Échange open.
    await page.setViewportSize({ width: 360, height: 780 });
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

    // Back #2: closes Échange and returns to Aujourd'hui at the exact same scroll position.
    await goBack(page);
    await expect(transcript(page)).toBeHidden();
    await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
    await expect.poll(() => dayScroller.evaluate((el) => el.scrollTop)).toBe(savedTop);
  });

  test('Foldable keyboard and rotation keep Échange open with draft, caret and focus', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { seeded: 10 });

    // M1: Foldable phone (673 × 841) opens keyboard -> 673 × 520 matches `beside`, then keyboard closes -> Échange stays open.
    await page.setViewportSize({ width: 673, height: 841 });
    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await field(page).tap();
    await field(page).fill('Bonjour pliant');
    await field(page).evaluate((el: HTMLTextAreaElement) => {
      el.focus();
      el.setSelectionRange(7, 7);
    });
    await page.setViewportSize({ width: 673, height: 520 });
    await expect(field(page)).toHaveValue('Bonjour pliant');
    await expect(field(page)).toBeFocused();
    expect(await field(page).evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);
    await page.setViewportSize({ width: 673, height: 841 });
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(field(page)).toHaveValue('Bonjour pliant');
    expect(await field(page).evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);

    // M2: Phone rotation 390 × 844 -> 844 × 390 -> 390 × 844 keeps Échange open.
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await page.setViewportSize({ width: 844, height: 390 });
    await expect(transcript(page)).toBeVisible();
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(field(page)).toHaveValue('Bonjour pliant');
  });

  test('A question arriving while Échange is open calls with its card', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { asks } = await start(page, { seeded: 8 });
    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

    // A new question arrives while Échange covers the day.
    asks.push({
      id: 'q-live-exchange',
      of: search.id,
      text: 'Faut-il geler la colonne de date ?',
      options: ['Oui', 'Non'],
      minutes: 1,
    });
    await poll(page);

    const callBtn = page.locator('#main-pane [data-part=call-open]');
    await expect(callBtn).toBeVisible();
    // Wait out the 300 ms arrival guard (`useFalls`) before tapping the call card.
    await page.waitForTimeout(350);
    await callBtn.tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toHaveCount(0);
    await expect(today(page)).toBeVisible();
  });

  test('Back from an order opened inside Échange returns to Échange at its reading place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, { seeded: 16 });
    chat.turns[6].reply = 'Regarde `dark` qui attend ta relecture.';
    await poll(page);

    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

    const targetTurn = transcript(page).locator('[data-part=message][data-turn-seq="7"]');
    const main = page.locator('#main-pane > main');
    await main.evaluate(
      (el) =>
        new Promise<void>((done) => {
          const target = el.querySelector<HTMLElement>('[data-part=message][data-turn-seq="7"]')!;
          el.addEventListener('scroll', () => requestAnimationFrame(() => done()), { once: true });
          target.scrollIntoView({ block: 'center' });
        }),
    );
    await expect(targetTurn).toBeInViewport();

    const link = targetTurn.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' });
    await link.tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();

    await goBack(page);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(targetTurn).toBeInViewport();
  });

  test('Focusing or pressing the day while beside covers Échange ends Échange on phone and foldable', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { seeded: 10 });

    // 1. Phone rotation: 390 × 844 -> 844 × 390 -> write in « Autre réponse » -> 390 × 844.
    await page.setViewportSize({ width: 390, height: 844 });
    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await page.setViewportSize({ width: 844, height: 390 });
    await page.locator('#day-pane').getByText('Autre réponse').tap();
    const otherField = page.locator('#day-pane [data-part=ask-decision] textarea');
    await expect(otherField).toBeVisible();
    await otherField.tap();
    await page.keyboard.type('Je garde');
    await expect(otherField).toHaveValue('Je garde');
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
    await expect(otherField).toBeFocused();
    await page.keyboard.type(' le trin');
    await expect(otherField).toHaveValue('Je garde le trin');
    await expect(page.getByRole('heading', { name: 'Reviews' })).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'Nouveau travail' })).toHaveCount(0);
    await otherField.fill('');

    // 2. Foldable keyboard: 673 × 841 -> 673 × 520 -> focus/write in day -> 673 × 841.
    await page.setViewportSize({ width: 673, height: 841 });
    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await page.setViewportSize({ width: 673, height: 520 });
    await otherField.tap();
    await page.keyboard.type('Pliant');
    await page.setViewportSize({ width: 673, height: 841 });
    await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
    await expect(otherField).toBeFocused();
    await page.keyboard.type(' ok');
    await expect(otherField).toHaveValue('Pliant ok');
  });

  test('Back from an agent or Ce qu’il fait pour toi opened in Échange returns to Échange at its reading place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, { seeded: 16 });
    chat.turns[6].reply = 'Regarde `t2` qui avance bien.';
    await poll(page);

    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

    const targetTurn = transcript(page).locator('[data-part=message][data-turn-seq="7"]');
    const main = page.locator('#main-pane > main');
    await main.evaluate(
      (el) =>
        new Promise<void>((done) => {
          const target = el.querySelector<HTMLElement>('[data-part=message][data-turn-seq="7"]')!;
          el.addEventListener('scroll', () => requestAnimationFrame(() => done()), { once: true });
          target.scrollIntoView({ block: 'center' });
        }),
    );
    await expect(targetTurn).toBeInViewport();

    // 1. Agent link -> agent page -> Back -> returns to Échange at turn 7.
    await targetTurn.getByRole('link').first().tap();
    await expect(page.getByRole('complementary', { name: /Discussion · Nora/ })).toBeVisible();
    await goBack(page);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(targetTurn).toBeInViewport();

    // 2. « Ce qu’il fait pour toi » opened from Échange -> Back -> returns to Échange at turn 7.
    await page.locator('#main-pane [data-part=open-chief-page]').tap();
    await expect(page.getByRole('heading', { name: 'Ce qu’il fait pour toi' })).toBeVisible();
    await goBack(page);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(targetTurn).toBeInViewport();
  });

  test('Back after closing the tab of an order opened in Échange stays on the day without resurrecting it', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, { seeded: 16 });
    chat.turns[6].reply = 'Regarde `dark` qui attend ta relecture.';
    await poll(page);

    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    const targetTurn = transcript(page).locator('[data-part=message][data-turn-seq="7"]');
    await targetTurn.scrollIntoViewIfNeeded();
    await targetTurn.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();

    // Close the order's tab via the phone thumb bar.
    const thumb = page.locator('[data-part=thumb]');
    await thumb.getByRole('button', { name: /Thème sombre/ }).tap();
    await page.getByRole('button', { name: /Fermer l’onglet Thème sombre/ }).tap();
    await expect(today(page)).toBeVisible();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toHaveCount(0);
    // Back leaves the app cleanly (0 history entries) instead of resurrecting the closed order or Échange.
    await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
    await page.goBack();
    expect(page.url()).toBe('about:blank');
  });

  test('Back after launching an order from Échange returns to Échange at its reading place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, { seeded: 16 });
    chat.turns[6].reply = 'Voici ce que je lancerais.\n\n```ordre\nprojet: portail\nnom: export-prevenir\n\nPrévenir quand un export est prêt\n```';
    await poll(page);

    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    const targetTurn = transcript(page).locator('[data-part=message][data-turn-seq="7"]');
    const main = page.locator('#main-pane > main');
    await main.evaluate(
      (el) =>
        new Promise<void>((done) => {
          const target = el.querySelector<HTMLElement>('[data-part=message][data-turn-seq="7"]')!;
          el.addEventListener('scroll', () => requestAnimationFrame(() => done()), { once: true });
          target.scrollIntoView({ block: 'center' });
        }),
    );
    await expect(targetTurn).toBeInViewport();

    const draft = targetTurn.getByRole('region', { name: 'Ordre écrit par le Chief : export-prevenir' });
    await draft.getByRole('button', { name: 'Lancer sur portail' }).tap();
    const openOrderBtn = draft.getByRole('button', { name: 'Voir l’ordre' });
    await expect(openOrderBtn).toBeVisible();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

    await openOrderBtn.tap();
    await expect(page.getByRole('heading', { level: 1, name: /Prévenir quand un export est prêt/ })).toBeVisible();

    await goBack(page);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(targetTurn).toBeInViewport();
    await expect(openOrderBtn).toBeVisible();
  });
});

test('Hidden conversation skips reads on polls under a review sheet and an order sheet, then reads once on return', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const { chat, calls } = await start(page, { seeded: 6 });
  await expect(transcript(page)).toContainText('Tour 5');

  // 1. Six polls under a review sheet: 0 conversation reads.
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toBeVisible();
  const readsBeforePr = calls.filter((q) => q.conversation).length;
  chat.turns.push({
    operation: 'op-pr',
    conversation: 'global',
    previous: 6,
    seq: 7,
    message: 'Nouvelle de Reviews',
    recipient: 'chief',
    sent: now,
    state: 'answered',
    reply: 'Message arrivé sous Reviews.',
    finished: now,
  });
  for (let i = 0; i < 6; i++) await poll(page);
  expect(calls.filter((q) => q.conversation).length - readsBeforePr, '0 reads during 6 polls on Reviews').toBe(0);

  // 2. Six polls under the sheet of an order: 0 conversation reads.
  await visit(page, 'Usine');
  await page.getByRole('list', { name: 'Ordres' }).getByRole('button', { name: /Thème sombre/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  const readsBeforeSheet = calls.filter((q) => q.conversation).length;
  chat.turns.push({
    operation: 'op-sheet',
    conversation: 'global',
    previous: 7,
    seq: 8,
    message: 'Nouvelle sous la fiche',
    recipient: 'chief',
    sent: now,
    state: 'answered',
    reply: 'Message arrivé sous la fiche.',
    finished: now,
  });
  for (let i = 0; i < 6; i++) await poll(page);
  expect(calls.filter((q) => q.conversation).length - readsBeforeSheet, '0 reads during 6 polls on order sheet').toBe(0);

  // 3. Return to Aujourd'hui: exactly 1 read, showing both messages that arrived meanwhile.
  const readsBeforeReturn = calls.filter((q) => q.conversation).length;
  await visit(page, 'Aujourd’hui');
  await expect(transcript(page)).toContainText('Message arrivé sous Reviews.');
  await expect(transcript(page)).toContainText('Message arrivé sous la fiche.');
  expect(calls.filter((q) => q.conversation).length - readsBeforeReturn, 'exactly 1 read on return').toBe(1);
});

test('A waiting receipt on reload costs one conversation read and one operation check', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const { chat, calls, state, holdRequest } = await start(page, { seeded: 4 });
  await expect(transcript(page)).toContainText('Tour 3');

  const key = `fleet:dialogue:local:${state.epoch}:global`;
  const held = holdRequest('message', true);
  await field(page).fill('Message à vérifier au rechargement');
  await field(page).press('Enter');
  await expect.poll(() => held.waiting()).toBe(true);

  // The daemon received the turn while the window lost the reply; reload must confirm with 1 conversation + 1 operation.
  const raw = await page.evaluate((k) => localStorage.getItem(k + ':pending'), key);
  expect(raw).toBeTruthy();
  const pending = JSON.parse(raw!);
  chat.turns.push({
    operation: pending.operation,
    conversation: 'global',
    previous: 4,
    seq: 5,
    message: pending.message,
    recipient: 'chief',
    sent: now,
    state: 'answered',
    reply: 'Reçu confirmé après rechargement.',
    finished: now,
    profileIdentity: pending.profileIdentity,
  });

  calls.length = 0;
  await page.reload();
  await expect(transcript(page)).toContainText('Reçu confirmé après rechargement.');
  await expect.poll(() => page.evaluate((k) => localStorage.getItem(k + ':pending'), key)).toBeNull();
  expect(calls.filter((q) => q.conversation).length, '1 conversation read on reload').toBe(1);
  expect(calls.filter((q) => q.operation).length, '1 operation check on reload').toBe(1);
});

test('An in-flight message survives a view change without sending twice', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const { chat, holdRequest } = await start(page, { seeded: 4 });
  await expect(transcript(page)).toContainText('Tour 3');

  const dispatchesBefore = chat.state.dispatches;
  const held = holdRequest('message', true);
  await field(page).fill('Message en vol pendant changement de vue');
  await field(page).press('Enter');
  await expect.poll(() => held.waiting()).toBe(true);

  // Switch away and back while the send RPC is still in flight.
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toBeVisible();
  await visit(page, 'Aujourd’hui');
  await expect(today(page)).toBeVisible();

  held.pass();
  await expect.poll(() => chat.turns.filter((t) => t.message === 'Message en vol pendant changement de vue').length, {
    message: 'message sent once across view change',
  }).toBe(1);
  await expect(transcript(page)).toContainText('Message en vol pendant changement de vue');
  expect(chat.state.dispatches - dispatchesBefore, 'single dispatch on daemon').toBe(1);
});

test('Escape in Échange focuses the Chief title first, then closes Échange', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 700 });
  await start(page, { seeded: 8 });

  await page.locator('#main-pane [data-part=open-exchange]').click();
  await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
  await field(page).click();
  await expect(field(page)).toBeFocused();

  // First Escape: leaves textarea and focuses Chief title; Échange stays open.
  await page.keyboard.press('Escape');
  await expect(page.locator('#main-pane [data-part=opening] h1')).toBeFocused();
  await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

  // Second Escape: closes Échange and returns focus to the Échange button when opened from it.
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toHaveCount(0);
  await expect(transcript(page)).toBeHidden();
  await expect(page.locator('#main-pane [data-part=open-exchange]')).toBeFocused();
});

test('Focusing the day at 1,200 px while beside covers Échange ends Échange on narrowing back to 800 px', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 700 });
  await start(page, { seeded: 8 });

  await page.locator('#main-pane [data-part=open-exchange]').click();
  await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

  await page.setViewportSize({ width: 1200, height: 820 });
  await page.locator('#day-pane').getByText('Autre réponse').click();
  const otherField = page.locator('#day-pane [data-part=ask-decision] textarea');
  await expect(otherField).toBeVisible();
  await otherField.click();
  await page.keyboard.type('Je garde');

  await page.setViewportSize({ width: 800, height: 700 });
  await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
  await expect(otherField).toBeFocused();
  await page.keyboard.type(' le trin');
  await expect(otherField).toHaveValue('Je garde le trin');
  await expect(page.getByRole('heading', { name: 'Reviews' })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Nouveau travail' })).toHaveCount(0);
});

test('A stalled in-flight read before hiding does not block the fresh read on return', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const { chat, calls, holdRequest } = await start(page, { seeded: 6 });
  await expect(transcript(page)).toContainText('Tour 5');

  // Start a conversation poll that stalls in flight before switching away.
  const held = holdRequest('conversation', true);
  await poll(page);
  await expect.poll(() => held.waiting()).toBe(true);

  // Switch to a review sheet while the old read is still stuck, and receive a new turn + poll.
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toBeVisible();
  const readsOnPr = calls.filter((q) => q.conversation).length;
  chat.turns.push({
    operation: 'op-stalled-return',
    conversation: 'global',
    previous: 6,
    seq: 7,
    message: 'Nouvelle pendant lecture bloquée',
    recipient: 'chief',
    sent: now,
    state: 'answered',
    reply: 'Message arrivé pendant la lecture bloquée.',
    finished: now,
  });
  await poll(page);
  expect(calls.filter((q) => q.conversation).length - readsOnPr, '0 reads while hidden').toBe(0);

  // Returning must launch a fresh read even though `held` has never resolved.
  await visit(page, 'Aujourd’hui');
  await expect(transcript(page)).toContainText('Message arrivé pendant la lecture bloquée.');
});
test('Hidden conversation does not request skills for completion until shown', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  let skills = false;
  const rig = await day(page, {
    ...night(),
    today: true,
    adjust(board) {
      board.desktop.skills = skills;
      board.prs!.requests = [{ repo: 'atelier/docs', number: 17, title: 'Corriger les exemples', author: 'lea' }];
    },
  });
  const calls = journal(rig.chat);
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toBeVisible();
  const before = calls.filter((q) => q.skills).length;
  skills = true;
  await poll(page);
  await poll(page);
  expect(calls.filter((q) => q.skills).length - before, '0 skills requests while conversation is hidden').toBe(0);

  await visit(page, 'Aujourd’hui');
  await expect.poll(() => calls.filter((q) => q.skills).length - before).toBe(1);
});

test.describe('Phone keyboard Back in Échange', () => {
  test.use(small);

  test('Closing the phone keyboard in Échange without a phantom history step lets an immediate Back close Échange', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { seeded: 10 });
    await page.setViewportSize({ width: 360, height: 780 });
    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();

    // Open keyboard: Android closes its IME before webView.goBack(), so opening it must not push a phantom history entry.
    await expect.poll(() => page.evaluate(() => history.state?.entries ?? 0)).toBe(1);
    await field(page).tap();
    await page.setViewportSize({ width: 360, height: 420 });
    await expect.poll(() => page.evaluate(() => history.state?.entries ?? 0)).toBe(1);

    // System closes keyboard (viewport restores, no webView.goBack()): immediate Back closes Échange on the first press.
    await page.setViewportSize({ width: 360, height: 780 });
    await page.evaluate(() => new Promise<void>((done) => {
      addEventListener('popstate', () => done(), { once: true });
      history.back();
    }));
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toHaveCount(0);
    await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
  });
});
