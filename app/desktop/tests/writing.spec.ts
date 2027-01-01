import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { beside, day, every, morning } from './beside';
import { order } from './factory';
import { pocket } from './phone';
import { entries } from './queue';
import { caretAt, deaf, find, ink, lines, open, poll, precision, projectPage, result, scrolls, seedMessages, today, toProject, visit } from './rig';
import { act, agent, checking, look, other, read, ready } from './sheet';

/** Somewhere the owner writes. */
interface Place {
  /** The window that it needs. */
  start?(page: Page): Promise<Rig>;
  /** From a window that has just opened to its texts, once all that their act waits for is there but them. */
  reach(page: Page): Promise<Locator>;
  act: string | RegExp;
  /** Each text by its name, with the most that the daemon takes of it when it counts it whole. */
  texts: Record<string, number | undefined>;
  /** How many lines of each show at most in this window, where it is not 14. */
  rows?: number[];
  /** Enter sends a message. Anywhere else it starts a line. */
  message?: true;
}
type Rig = Awaited<ReturnType<typeof open>>;

const now = Date.parse('2026-12-15T10:00:00Z');
const usine = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true });

const factory = (page: Page) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) =>
      Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        expects: true,
        orders: [order('export', 'building', now, { title: 'Exporter', acts: ['suspend', 'abandon'], who: 'owner', action: 'answer it' })],
      }),
  });

async function newOrder(page: Page) {
  await visit(page, 'Usine');
  await usine(page).getByRole('button', { name: 'Nouveau travail' }).click();
  return page.getByRole('form', { name: 'Nouveau travail' });
}

/** Opens the name of a work that is not launched yet, and leads to its field. */
async function rename(form: Locator) {
  await form.getByRole('button', { name: /^Nom du travail/ }).click();
  return form.getByRole('textbox', { name: 'Nom du travail' });
}

async function ends(page: Page, how: string) {
  await visit(page, 'Usine');
  await look(page, 'Exporter');
  await (await other(page, how)).click();
  return page.getByRole('alertdialog');
}

/** Shows a text that is folded, unless what was kept there has shown it already. */
async function unfold(text: Locator, by: Locator) {
  await text.or(by).first().waitFor();
  if (!(await text.count())) await by.click();
}

async function pull(page: Page) {
  await visit(page, 'Mes PR');
  const result = page.getByRole('button', { name: 'Voir le résultat' });
  await unfold(result, page.getByText('Affiner les droits'));
  await result.click();
  return page.getByRole('dialog', { name: 'Résultat de la PR' });
}

/** Every text of the window. A new one joins with one line. */
const places: Record<string, Place> = {
  'a message to Fleet': {
    reach: async (page) => page.locator('[data-part=composer]'),
    act: 'Envoyer',
    texts: { 'Message à Fleet': 8192 },
    rows: [8],
    message: true,
  },
  'a message to an agent': {
    start: (page) => day(page, morning()),
    async reach(page) {
      const list = await every(page);
      await list.getByRole('listitem').getByRole('button').filter({ hasText: 'Iris' }).first().click();
      await unfold(beside(page).getByRole('textbox'), beside(page).getByRole('button', { name: /^Écrire à l’agent/ }));
      return beside(page);
    },
    act: /^Envoyer/,
    texts: { 'Message direct à': 8192 },
    rows: [8],
    message: true,
  },
  'an answer': {
    async reach(page) {
      const card = page.locator('[data-part=ask-decision]');
      await unfold(card.getByRole('textbox'), card.locator('[data-option-other]'));
      return card;
    },
    act: 'Continuer',
    texts: { 'Autre réponse': 4096 },
    rows: [12],
  },
  'a detail beside a choice': {
    async reach(page) {
      const card = page.locator('[data-part=ask-decision]');
      await card.getByRole('radio', { name: /Griser/ }).check();
      await unfold(card.getByRole('textbox'), card.getByRole('button', { name: 'Ajouter une précision' }));
      return card;
    },
    act: 'Continuer',
    texts: { [precision]: 4096 - '[grey] Griser le bouton Exporter\n'.length },
    rows: [12],
  },
  'an answer from the day': {
    async reach(page) {
      await today(page).click();
      const card = page.locator('[data-part=day] [data-part=ask-decision]');
      await unfold(card.getByRole('textbox'), card.locator('[data-option-other]'));
      return card;
    },
    act: 'Continuer',
    texts: { 'Autre réponse': 4096 },
  },
  'an order': {
    start: factory,
    reach: newOrder,
    act: /^Lancer/,
    texts: { Demande: 64 * 1024, 'Résultat attendu': 300, 'À ne pas changer': 300 },
    rows: [17, 8, 8],
  },
  'the line of a project': {
    start: factory,
    async reach(page) {
      await visit(page, 'Usine');
      const line = projectPage(page);
      if (!await line.isVisible()) await toProject(page);
      for (const [part, label] of [['Code', 'Consignes pour l’agent'], ['Réservé', 'Fichiers et dossiers réservés']])
        await unfold(line.getByLabel(label), line.getByRole('button', { name: 'Changer · ' + part }));
      await unfold(line.getByLabel('Nom de l’étape 1'), line.getByRole('button', { name: 'Ajouter une étape' }));
      await line.getByLabel('Nom de l’étape 1').fill('changelog');
      return line;
    },
    act: /^Revoir/,
    texts: { 'Consignes pour l’agent': 300, 'Ce que demande l’étape 1': 300, 'Fichiers et dossiers réservés': undefined },
  },
  'why an order waits': { start: factory, reach: (page) => ends(page, 'Suspendre…'), act: 'Suspendre', texts: { Pourquoi: 1000 }, rows: [6] },
  'why an order ends': { start: factory, reach: (page) => ends(page, 'Abandonner…'), act: 'Abandonner', texts: { Pourquoi: 1000 }, rows: [6] },
  'why a proposal is refused': {
    start: (page) =>
      open(page, undefined, true, true, {
        now,
        eligible: false,
        prepare: ({ queue }) => {
          queue.enabled = true;
          queue.items = entries('proposal', 1, now, 'p');
          queue.proposals = {
            p0: {
              ...{ id: 'p0', agent: 'ops', project: 'portail', tool: 'github.comment', args: {}, summary: 'Répondre' },
              ...{ preconditions: [], status: 'pending', createdAt: new Date(now - 60_000).toISOString() },
              ...{ expiresAt: new Date(now + 3_600_000).toISOString() },
            },
          };
        },
      }),
    async reach(page) {
      await visit(page, 'Fleet');
      await find(page, 'Toutes les demandes');
      await page.locator('[data-reference]').first().click();
      const question = page.getByRole('region', { name: 'Proposition' });
      await question.getByRole('radio', { name: /Refuser/ }).check();
      const reason = question.getByRole('combobox', { name: 'Raison' });
      if (!(await reason.inputValue())) await reason.selectOption({ index: 1 });
      return question;
    },
    act: 'Refuser',
    texts: { 'Précision, facultative': 1000 },
  },
  'a correction': {
    async reach(page) {
      const dialog = await pull(page);
      await unfold(dialog.getByLabel('Ce qui doit changer'), dialog.getByText('Demander une correction'));
      return dialog;
    },
    act: 'Envoyer à l’agent',
    texts: { 'Ce qui doit changer': 4096 },
  },
  'a check': {
    async reach(page) {
      const dialog = await pull(page);
      await dialog.getByRole('button', { name: 'Ajouter une vérification' }).click();
      return dialog;
    },
    act: 'Enregistrer mon observation',
    texts: { Scénario: 180, 'Étapes suivies': 2048, 'Comportement observé': 4096 },
  },
  'a request for a review': {
    async reach(page) {
      const dialog = await pull(page);
      await unfold(dialog.getByLabel('Message de review'), dialog.getByText('Demander une review'));
      await dialog.getByLabel('Destinataire Slack').selectOption('dm:lea');
      return dialog;
    },
    act: 'Relire la demande',
    texts: { 'Message de review': 1200 },
  },
};
const start = (page: Page, { start }: Place) => (start ? start(page) : open(page, undefined, true, true));

/** A field is as high as its text, up to the limit of its style. Past it, it scrolls to the line that was just typed. */
const shown = (field: Locator) =>
  field.evaluate((el: HTMLElement) => {
    const { maxHeight, lineHeight } = getComputedStyle(el);
    return {
      whole: el.scrollHeight <= el.clientHeight || el.offsetHeight >= parseFloat(maxHeight) - 1,
      end: el.scrollHeight - el.clientHeight - el.scrollTop < parseFloat(lineHeight),
    };
  });

/** Whether what is said of the limit of a field shows whole: neither scrolled away nor under what stays at the foot. */
const told = (place: Locator) =>
  place.getByText(/^Encore \d|de trop/).filter({ visible: true }).evaluate((el) => {
    const { left, top, height } = el.getBoundingClientRect();
    return [1, height / 2, height - 1].every((y) => document.elementFromPoint(left + 4, top + y) === el);
  });

/** Where one presses the first letter that a text shows in red, then the last one, or nowhere. The letters are left out: smoothed, some have a red edge. */
async function tinted(page: Page, field: Locator) {
  const paper = await page.context().newPage();
  const ends = await paper.evaluate(
    async (image) => {
      const picture = new Image();
      picture.src = 'data:image/png;base64,' + image;
      await picture.decode();
      const { width, height } = picture;
      const canvas = Object.assign(document.createElement('canvas'), { width, height }).getContext('2d')!;
      canvas.drawImage(picture, 0, 0);
      const { data } = canvas.getImageData(0, 0, width, height);
      const red = Array.from({ length: width * height }, (_, i) => i).filter((i) => data[4 * i] - data[4 * i + 2] > 12);
      return [red.at(0), red.at(-1)].flatMap((i) => (i === undefined ? [] : [[i % width, Math.floor(i / width)]]));
    },
    (await field.screenshot({ caret: 'hide', style: 'textarea { color: transparent !important }' })).toString('base64'),
  );
  await paper.close();
  const { x, y } = (await field.boundingBox())!;
  /** A little inside, both ways. */
  return ends.map(([left, top], i) => [x + left + 1 - 2 * i, y + top + 4 - 8 * i] as const);
}
/** Where a press on the first letter in red puts the caret, or on the last one. */
async function onRed(page: Page, field: Locator, last = false) {
  const spot = (await tinted(page, field)).at(last ? 1 : 0);
  if (spot) await page.mouse.click(...spot);
  return spot && field.evaluate((el: HTMLTextAreaElement) => el.selectionStart);
}

for (const [name, one] of Object.entries(places)) {
  const { act, texts, message, rows = [] } = one;
  test(`${name} grows with its text, keeps one that is too long, and leaves with Ctrl Enter`, { tag: '@flow' }, async ({ page }) => {
    await start(page, one);
    const place = await one.reach(page);
    const send = place.getByRole('button', { name: act });
    for (const text of Object.keys(texts)) await place.getByLabel(text).fill('Un mot');
    if (!message)
      await send.evaluate((button) => {
        const { dataset } = document.documentElement;
        const press = (e: Event) => {
          e.preventDefault();
          e.stopImmediatePropagation();
          dataset.pressed = `${Number(dataset.pressed ?? 0) + 1}`;
        };
        button.addEventListener('click', press, true);
      });

    let pressed = 0;
    for (const [i, [text, most]] of Object.entries(texts).entries()) {
      const field = place.getByLabel(text);
      await field.press('End');
      await field.press(message ? 'Shift+Enter' : 'Enter');
      await expect(field, text).toHaveValue('Un mot\n');
      const heights: number[] = [];
      for (const many of [3, 12, 60]) {
        await field.fill('Une ligne\n'.repeat(many - 1) + 'La dernièr');
        await field.press('e');
        await expect.poll(() => shown(field), `${text}, ${many} lines`).toEqual({ whole: true, end: true });
        heights.push((await field.boundingBox())!.height);
      }
      expect(await lines(field), text).toBe(rows[i] ?? 14);
      expect(heights[1], text).toBeGreaterThan(heights[0]);

      if (most) {
        const long = 'Un mot ' + 'a'.repeat(most);
        await field.fill(long.slice(0, most - 1));
        await expect(field).toHaveAccessibleDescription(/Encore 1 (caractère|octet)$/);
        await expect(place.getByText('Bientôt trop long.')).toHaveCount(1);
        await expect.poll(() => told(place), text).toBe(true);
        await expect(field).not.toHaveAttribute('aria-invalid');
        await expect(send).toBeEnabled();
        await field.fill(long.slice(0, most) + 'a🙂'.repeat(6));
        await expect(field).toHaveAccessibleDescription(/12 caractères de trop, .+ au plus$/);
        await expect(place.getByText('Texte trop long.')).toHaveCount(1);
        await expect.poll(() => told(place), text).toBe(true);
        await expect(field).toHaveAttribute('aria-invalid', 'true');
        await expect(send).toBeDisabled();
        await field.press('Control+Enter');
        expect((await field.inputValue()).length, text).toBe(most + 18);
        await field.evaluate((el) => (el.scrollTop = el.scrollHeight));
        await expect.poll(() => onRed(page, field), `${text}, where the red starts`).toBe(most);
        await expect.poll(() => onRed(page, field, true), `${text}, where it ends`).toBe(most + 18);
      }

      await field.fill('Un mot');
      await expect.poll(async () => (await field.boundingBox())!.height, text).toBeLessThan(heights[1]);
      await expect(place, text).not.toContainText('de trop');
      await expect(send).toBeEnabled();
      await page.keyboard.down('Control');
      for (let held = 0; held < 3; held++) await page.keyboard.down('Enter');
      await page.keyboard.up('Enter');
      await page.keyboard.up('Control');
      if (message) {
        await expect(page.getByText('Un mot', { exact: true })).toHaveCount(1);
        await expect(field).toHaveValue('');
      } else await expect(page.locator('html'), text).toHaveAttribute('data-pressed', `${++pressed}`);
    }
  });
}

test('What is too long is red on its own words in a narrower box, once it scrolls, and with a file beside it', { tag: '@flow' }, async ({ page }) => {
  await deaf(page);
  await page.setViewportSize({ width: 1280, height: 900 });
  await open(page, undefined, true, true);
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  const says = page.locator('.composer-box > small');
  /** `up` from the end of the text. */
  const first = async (up = 0) => {
    await field.evaluate((el, up) => (el.scrollTop = el.scrollHeight - el.clientHeight - up), up);
    return onRed(page, field);
  };
  const text = Array.from({ length: 400 }, (_, i) => `\tLigne ${i} : le tri reste, et le filtre avec lui, quand on revient`).join('\n');
  await field.fill(text.slice(0, 8192 + 150));
  await expect(says).toHaveText('150 caractères de trop, 8 Ko au plus');
  await expect.poll(() => first()).toBe(8192);
  await page.setViewportSize({ width: 720, height: 900 });
  await expect.poll(() => first()).toBe(8192);
  await expect.poll(() => first(48)).toBe(8192);

  await field.fill('Le tri reste, et le filtre avec lui. '.repeat(700));
  await expect(says).toHaveText(/ de trop, 8 Ko au plus$/);
  /** Two hundred lines are not drawn one by one, and none of their words is left out. */
  await field.evaluate((el) => (el.scrollTop = 0.8 * el.scrollHeight));
  await expect.poll(async () => {
    const [[left, top] = [0, 0], [right, bottom] = [0, 0]] = await tinted(page, field);
    return bottom - top > 6 * 24 && right - left > 400;
  }).toBe(true);
  expect(await field.evaluate((el) => getComputedStyle(el).backgroundImage.split('linear-gradient').length)).toBeLessThan(65);
  const { x } = (await field.boundingBox())!;
  for (const start of ['', 'La suite']) {
    /** At once, as they are pasted: `fill` takes seconds to type so many lines. */
    await field.evaluate((el, text) => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(el, text);
      el.dispatchEvent(new Event('input', { bubbles: true }));
    }, 'a'.repeat(8192) + start + '\n'.repeat(4100) + 'x');
    await field.evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect.poll(async () => (await tinted(page, field)).map(([left]) => left - x < 14), `after « ${start} »`).toEqual([true, false]);
  }

  const alone = text.slice(0, 8192 - 20);
  await field.fill(alone);
  await expect(says).toHaveText('Encore 20 octets');
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await expect(says).toHaveText(/ de trop, 8 Ko au plus$/);
  await expect.poll(() => first()).toBe(alone.length - parseInt((await says.textContent())!));
  await page.getByRole('button', { name: 'Retirer notes.txt' }).click();
  await expect(says).toHaveText('Encore 20 octets');
  await expect.poll(() => tinted(page, field)).toEqual([]);
});

test('What is too long takes its red when the hand rests, and loses it with the letters that a held key takes away', { tag: '@flow' }, async ({ page }) => {
  await deaf(page);
  await page.clock.install();
  await open(page, undefined, true, true);
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.fill('a'.repeat(8181) + '\n' + 'a'.repeat(10 + 5));
  await field.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect.poll(async () => (await tinted(page, field)).length).toBe(2);
  await page.clock.pauseAt(new Date(Date.now() + 3_600_000));
  const end = async () => (await tinted(page, field))[1][0];
  const first = await end();
  const press = async (key: string) => {
    for (let i = 0; i < 12; i++) {
      await field.press(key);
      await page.clock.runFor(30);
    }
  };
  await press('m');
  expect(await end()).toBe(first);
  await page.clock.runFor(100);
  const far = await end();
  expect(far).toBeGreaterThan(first + 100);
  await press('Backspace');
  expect(await end()).toBeLessThan(first + 50);
  for (let i = 0; i < 5; i++) await field.press('Backspace');
  expect(await tinted(page, field)).toEqual([]);
});

test('What is too long waits for the hand to rest in a field that gets taller too', { tag: '@flow' }, async ({ page }) => {
  await deaf(page);
  await page.clock.install();
  await start(page, places['a check']);
  const field = (await places['a check'].reach(page)).getByLabel('Scénario');
  await field.fill('a'.repeat(175) + '\n' + 'a'.repeat(10));
  await expect.poll(async () => (await tinted(page, field)).length).toBe(2);
  await page.clock.pauseAt(new Date(Date.now() + 3_600_000));
  const before = await tinted(page, field);
  const { height } = (await field.boundingBox())!;
  await field.press('Enter');
  await field.press('m');
  expect((await field.boundingBox())!.height).toBeGreaterThan(height);
  expect(await tinted(page, field)).toEqual(before);
  await page.clock.runFor(100);
  expect((await tinted(page, field))[1][1]).toBeGreaterThan(before[1][1] + 10);
});

test('What is too long loses its red with the lines that a held key takes away in a field that gets lower', { tag: '@flow' }, async ({ page }) => {
  await deaf(page);
  await page.clock.install();
  await start(page, places['a check']);
  const field = (await places['a check'].reach(page)).getByLabel('Scénario');
  await field.fill('a'.repeat(175) + '\n'.repeat(8) + 'a'.repeat(9));
  await expect.poll(async () => (await tinted(page, field)).length).toBe(2);
  await page.clock.pauseAt(new Date(Date.now() + 3_600_000));
  const [, [, before]] = await tinted(page, field);
  for (let i = 0; i < 9; i++) await field.press('ArrowLeft');
  for (let i = 0; i < 3; i++) {
    await field.press('Backspace');
    /** Its picture lets a frame pass. */
    await tinted(page, field);
    await page.clock.runFor(35);
  }
  expect((await tinted(page, field)).map(([, y]) => y < before - 40)).toEqual([true, true]);
});

test('The line under a request is red as long as the request is too long, under who writes it too', { tag: '@flow' }, async ({ page }) => {
  await start(page, places['an order']);
  const field = (await places['an order'].reach(page)).getByLabel('Demande');
  const line = () => field.evaluate((el) => {
    const request = el.closest('.request')!;
    return [getComputedStyle(request).getPropertyValue('--line'), getComputedStyle(request, '::after').outlineColor];
  });
  await field.fill('a'.repeat(64 * 1024));
  const [calm, ring] = await line();
  await field.fill('a'.repeat(64 * 1024 + 1));
  await expect.poll(line).toEqual(['#b53b31', 'rgb(181, 59, 49)']);
  await field.fill('a');
  await expect.poll(line).toEqual([calm, ring]);
});

test('What a field says of its limit comes into view, wherever one writes in the text', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  await start(page, places['a check']);
  const dialog = await places['a check'].reach(page);
  const field = dialog.getByLabel('Étapes suivies');
  /** The page stands with the end of the field at its foot, and the owner in the middle of the text. */
  const low = () =>
    field.evaluate((el: HTMLTextAreaElement) => {
      let page = el.parentElement!;
      while (getComputedStyle(page).overflowY !== 'auto') page = page.parentElement!;
      page.scrollTop += el.getBoundingClientRect().bottom - page.getBoundingClientRect().bottom;
      el.setSelectionRange(9, 9);
    });
  await field.fill('a'.repeat(1940));
  await page.reload();
  await places['a check'].reach(page);
  await low();
  await field.press('a');
  await expect(field).toHaveAccessibleDescription(/Encore 107 octets$/);
  await expect.poll(() => told(dialog)).toBe(true);
  await low();
  await page.keyboard.insertText('a'.repeat(110));
  await expect(field).toHaveAccessibleDescription(/3 caractères de trop/);
  await expect.poll(() => told(dialog)).toBe(true);
});

/** The daemon counts the blanks that end a message, not those that end a reason, and several in a sentence as one. */
for (const [name, text, end] of [
  ['why an order waits', 'Pourquoi', 'aaa\n\n'],
  ['a message to Fleet', 'Message à Fleet', 'aaa\n\n'],
  ['an answer', 'Autre réponse', 'aaa'],
  ['an order', 'Résultat attendu', 'a\n\n\na'],
] as const)
  test(`${name} is red from its first letter too many, whatever its blanks, and so is its box once one leaves it`, { tag: '@flow' }, async ({ page }) => {
    await start(page, places[name]);
    const field = (await places[name].reach(page)).getByLabel(text);
    const most = places[name].texts[text]!;
    const line = () => field.evaluate((el) => getComputedStyle(el.closest('.field-box, .composer-box, .choice-row')!).borderColor);
    await field.blur();
    await expect(field).not.toBeFocused();
    const calm = await line();
    await field.fill('a'.repeat(most) + end);
    await expect(field).toHaveAttribute('aria-invalid', 'true');
    await field.evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect.poll(() => onRed(page, field)).toBe(most);
    expect(await line(), 'its ring says enough while one writes there').toBe(calm);
    await field.blur();
    await expect.poll(line).toBe('rgb(181, 59, 49)');
    await field.fill('a'.repeat(most));
    await field.blur();
    await expect.poll(line).toBe(calm);
  });

/** Whether a text goes on over what shows of it and under that, as it fades there, and how far down its thread stands. */
const goesOn = (field: Locator) =>
  field.evaluate((el) => {
    const { maskImage, backgroundImage, backgroundPosition } = getComputedStyle(el);
    const [over, under] = ['[data-over]', '[data-under]'].map((one) => el.matches(one));
    const drawn = [maskImage, backgroundImage].every((one) => one !== 'none');
    return { over, under, drawn, thread: drawn ? Math.round(parseFloat(backgroundPosition.split(' ').at(-1)!)) : undefined };
  });
/** How far the line of its caret is from the nearest edge of what shows. */
const inside = (field: Locator) =>
  field.evaluate((el: HTMLTextAreaElement) => {
    const { paddingTop, lineHeight } = getComputedStyle(el);
    const high = parseFloat(lineHeight);
    const top = parseFloat(paddingTop) + (el.value.slice(0, el.selectionEnd).split('\n').length - 1) * high - el.scrollTop;
    return Math.min(top, el.clientHeight - top - high);
  });

for (const name of ['a message to Fleet', 'an answer', 'an order'])
  test(`${name} longer than its box fades where it goes on, never on the line one writes, and a thread says where one is`, { tag: '@flow' }, async ({ page }) => {
    const one = places[name];
    await start(page, one);
    const field = (await one.reach(page)).getByLabel(Object.keys(one.texts)[0]);
    const whole = { over: false, under: false, drawn: false, thread: undefined };
    await field.fill('Une ligne');
    await expect.poll(() => goesOn(field)).toEqual(whole);
    expect((await ink(page, field)).thread).toBe(0);

    await field.fill('Une ligne\n'.repeat(39) + 'La dernièr');
    await field.press('e');
    await expect.poll(() => goesOn(field)).toEqual({ over: true, under: false, drawn: true, thread: 100 });
    const end = await ink(page, field);
    expect(end.thread).toBeGreaterThan(8);
    expect(end.over).toBeLessThan(0.01);
    expect(end.lines[0]).toBeLessThan(0.9);
    for (const one of end.lines.slice(1)) expect(one).toBeGreaterThan(0.99);
    for (let i = 0; i < 20; i++) await field.press('ArrowUp');
    await expect.poll(() => goesOn(field)).toMatchObject({ over: true, under: true, drawn: true });
    expect((await goesOn(field)).thread).toBeGreaterThan(40);
    expect((await goesOn(field)).thread).toBeLessThan(80);
    expect(await inside(field)).toBeGreaterThanOrEqual(16);

    await field.evaluate((el) => (el.scrollTop = 0));
    await expect.poll(() => goesOn(field)).toEqual({ over: false, under: true, drawn: true, thread: 0 });
    const top = await ink(page, field);
    for (const one of top.lines.slice(0, -1)) expect(one).toBeGreaterThan(0.99);
    expect(top.lines.at(-1)).toBeLessThan(0.9);
    expect(top.under).toBeLessThan(0.01);
    await caretAt(field, 0);
    for (let i = 0; i < 20; i++) await field.press('ArrowDown');
    const away = await inside(field);
    expect(away).toBeGreaterThanOrEqual(16);
    /** The owner scrolls, then goes on with the same line. */
    await field.evaluate((el, by) => (el.scrollTop -= by), away);
    expect(await inside(field)).toBe(0);
    await field.press('a');
    await expect.poll(() => inside(field)).toBeGreaterThanOrEqual(16);

    await field.fill('Une ligne');
    await expect.poll(() => goesOn(field)).toEqual(whole);
  });

/** Its width has not changed: only what the window leaves it. */
test('A text ends on a whole line in a low window too, and fades there until the window is higher', { tag: '@flow' }, async ({ page }) => {
  await deaf(page);
  await page.setViewportSize({ width: 1000, height: 820 });
  await open(page, undefined, true, true);
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.fill('Une ligne\n'.repeat(6) + 'La dernière');
  expect(await lines(field)).toBe(7);
  for (const height of [420, 380, 340, 300]) {
    await page.setViewportSize({ width: 1000, height });
    await expect.poll(async () => (await lines(field)) % 1, `${height} px`).toBe(0);
    expect(await lines(field), `${height} px`).toBeLessThan(7);
    await expect.poll(async () => (await goesOn(field)).drawn, `${height} px`).toBe(true);
  }
  await page.setViewportSize({ width: 1000, height: 820 });
  await expect.poll(() => goesOn(field)).toMatchObject({ over: false, under: false, drawn: false });
});

for (const [name, one] of Object.entries(places))
  test(`${name} is there with its caret once it opens again, and after a reload`, { tag: '@flow' }, async ({ page }) => {
    await start(page, one);
    const names = Object.keys(one.texts);
    const written = (text: string) => `${text}, en deux\nlignes`;
    const is = async (caret?: number) => {
      const place = await one.reach(page);
      for (const text of names) await expect(place.getByRole('textbox', { name: text })).toHaveValue(written(text));
      const last = place.getByRole('textbox', { name: names.at(-1)! });
      await expect.poll(() => last.evaluate((el: HTMLTextAreaElement) => el.selectionStart)).toBe(caret ?? written(names.at(-1)!).length);
    };
    const place = await one.reach(page);
    for (const text of names) await place.getByRole('textbox', { name: text }).fill(written(text));
    await caretAt(place.getByRole('textbox', { name: names.at(-1)! }), 4);
    const over = page.getByRole('dialog').or(page.getByRole('alertdialog'));
    await expect(async () => {
      if (await over.count()) await page.keyboard.press('Escape');
      await expect(over).toHaveCount(0, { timeout: 500 });
    }).toPass();
    for (const name of ['Reviews', 'Fleet'] as const) await visit(page, name);
    await is(4);
    await page.reload();
    await is();
  });

test('A refusal that was left keeps its reason', { tag: '@flow' }, async ({ page }) => {
  const one = places['why a proposal is refused'];
  await start(page, one);
  const reason = (await one.reach(page)).getByRole('combobox', { name: 'Raison' });
  await reason.selectOption({ index: 2 });
  const chosen = await reason.inputValue();
  await page.reload();
  await one.reach(page);
  await expect(reason).toHaveValue(chosen);
});

const unkept = (page: Page) =>
  page
    .getByText(/^Le brouillon reste seulement dans cette fenêtre|Le brouillon ne sera pas conservé|^Brouillon en mémoire uniquement/)
    .filter({ visible: true });

for (const [name, one] of Object.entries(places))
  test(`${name} says that this device keeps nothing more`, { tag: '@flow' }, async ({ page }) => {
    await start(page, one);
    const place = await one.reach(page);
    const said = unkept(page);
    await expect(said).toHaveCount(0);
    await page.evaluate(() => {
      Storage.prototype.setItem = () => {
        throw new DOMException('full', 'QuotaExceededError');
      };
    });
    await place.getByLabel(Object.keys(one.texts)[0]).pressSequentially('Un mot');
    await expect(said).toHaveCount(1);
    await expect(said).toBeInViewport();
  });

/** The line to Fleet falls or is back, and the window knows. */
async function connected(page: Page, { state }: Rig, on: boolean) {
  state.offline = !on;
  await poll(page);
  const lost = page.getByRole('button', { name: /^Machine : .*hors connexion/, includeHidden: true });
  await expect(lost).toHaveCount(on ? 0 : 1);
}

/** The list of requests is private: it leaves with the connection, and what was written there waits on the device. */
for (const [name, one] of Object.entries(places).filter(([name]) => name !== 'why a proposal is refused'))
  test(`${name} goes on through an outage`, { tag: '@flow' }, async ({ page }) => {
    const rig = await start(page, one);
    const field = (await one.reach(page)).getByLabel(Object.keys(one.texts)[0]);
    await field.fill('Avant, ');
    for (const on of [false, true]) {
      await connected(page, rig, on);
      await page.keyboard.type(on ? 'et après.' : 'pendant ');
    }
    await expect(field).toHaveValue('Avant, pendant et après.');
    await expect(field).toBeFocused();
  });

/** A source is late or on time again, and the window says so over its page. */
async function late(page: Page, { state }: Rig, is: boolean) {
  state.late = is;
  await poll(page);
  await expect(page.locator('[data-part=late] > *')).toHaveCount(is ? 1 : 0);
}
/** Two frames later: what the browser makes up for by itself comes after the change. */
const topOf = (part: Locator) =>
  part.evaluate(async (el) => {
    for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
    return Math.round(el.getBoundingClientRect().top);
  });

/** It stays there while something comes over it, and once that has left. */
async function stays(part: Locator, comes: (is: boolean) => Promise<void>, what?: string) {
  const before = await topOf(part);
  for (const is of [true, false]) {
    await comes(is);
    await expect.poll(() => topOf(part), what).toBe(before);
  }
}

/** The list of requests leaves with the connection, and a dialog with nothing to scroll stays in the middle. */
for (const [name, one] of Object.entries(places).filter(([name]) => !['why a proposal is refused', 'a correction'].includes(name)))
  test(`${name} stays where the owner writes it when Fleet stops, in a low window`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 410 });
    const rig = await start(page, one);
    const place = await one.reach(page);
    for (const text of Object.keys(one.texts)) {
      /** By the keys, which bring the line into view. */
      await place.getByLabel(text).click();
      await page.keyboard.type('Un mot');
      await stays(place.getByLabel(text), (is) => connected(page, rig, !is), text);
    }
  });

/** With columns its question is pinned over the conversation, and nothing there scrolls under a strip. */
for (const name of ['an answer', 'a detail beside a choice'])
  for (const columns of [true, false])
    test(`${name} stays where the owner writes it, ${columns ? 'over' : 'in'} the conversation`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(columns ? { width: 1280, height: 820 } : { width: 1000, height: 600 });
      const rig = await start(page, places[name]);
      const field = (await places[name].reach(page)).getByRole('textbox');
      await field.fill('Un mot');
      await stays(field, (is) => connected(page, rig, !is));
      if (!columns) await stays(field, (is) => late(page, rig, is));
    });

test('an answer from the day stays where the owner writes it while the pointer is on the works', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  const one = places['an answer from the day'];
  const rig = await start(page, one);
  const field = (await one.reach(page)).getByRole('textbox');
  await field.click();
  await page.keyboard.type('Un mot');
  await page.locator('[data-part=works] [data-item]').first().hover();
  await field.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await stays(field, (is) => connected(page, rig, !is));
});

test('a message to Fleet stays where the owner writes it when the line over it was empty', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  const quiet: Parameters<typeof open>[1] = ({ desktop, threads, needsYou }) => {
    desktop.agents = desktop.missions = threads.items = [];
    needsYou.questions = { items: [], more: 0 };
  };
  const rig = await open(page, quiet, true, true, { prepare: (chat) => seedMessages(chat, 1) });
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.fill('Un mot');
  await stays(field, (is) => connected(page, rig, !is));
});

test('a message of review stays where the owner writes it when what stops it is said between the head and the field', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  const rig = await open(page, undefined, true, true);
  const dialog = await pull(page);
  const field = dialog.getByLabel('Message de review');
  await unfold(field, dialog.getByText('Demander une review'));
  await field.click();
  await page.keyboard.type('Un mot');
  await stays(field, (is) => connected(page, rig, !is));
});

/** How far its first line is under what is pinned over it. */
const under = async (field: Locator, head: Locator) =>
  (await topOf(field)) - (await head.evaluate((el) => Math.round(el.getBoundingClientRect().bottom)));

/** Scrolls their page until it is that far. */
async function put(page: Locator, field: Locator, head: Locator, to: number) {
  await page.evaluate((el, by) => (el.scrollTop += by), (await under(field, head)) - to);
  await expect.poll(() => under(field, head)).toBe(to);
}

/** Enough of them to be filtered, on a page longer than its window. */
const lists: Parameters<typeof open>[1] = ({ prs }) => {
  const [group] = prs!.groups!;
  group.items = Array.from({ length: 14 }, (_, i) => ({ ...group.items[0], number: 300 + i }));
  prs!.requests = group.items.map(({ repo, number }) => ({ repo, number, title: 'Avis' }));
};

test('A filter stays where the owner writes it, on a page that already keeps its place', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 410 });
  const rig = await open(page, lists, true, true);
  await visit(page, 'Mes PR');
  const field = page.getByRole('searchbox', { name: 'Filtrer mes PR' });
  await field.fill('a');
  await page.getByRole('main').evaluate((el) => (el.scrollTop = 24));
  await stays(field, (is) => late(page, rig, is));

  /** With columns its head is pinned, and goes down with its page. */
  await page.setViewportSize({ width: 1280, height: 820 });
  const head = page.getByRole('region', { name: 'Mes PR' }).locator('[data-part=head]');
  await put(page.getByRole('main'), field, head, 10);
  await late(page, rig, true);
  await expect.poll(() => under(field, head)).toBe(0);
});

test('A filter in Reviews stays where the owner writes it and clears the pinned head', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  const rig = await open(page, lists, true, true);
  await visit(page, 'Reviews');
  const field = page.getByRole('searchbox', { name: 'Filtrer les reviews' }).filter({ visible: true });
  await field.fill('a');
  await page.getByRole('main').evaluate((el) => (el.scrollTop = 24));
  await stays(field, (is) => late(page, rig, is));

  await page.setViewportSize({ width: 1280, height: 820 });
  const head = page.getByRole('region', { name: 'Reviews' }).locator('[data-part=head]');
  await put(page.getByRole('main'), field, head, 10);
  await late(page, rig, true);
  await expect.poll(() => under(field, head)).toBe(0);
});

test('A page goes down under a strip, with its first lines, once nobody writes there', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  const one = places['an order'];
  const rig = await start(page, one);
  const field = (await one.reach(page)).getByLabel('Demande');
  await field.fill('Un mot');
  await field.blur();
  await usine(page).evaluate((el) => (el.scrollTop = 0));
  await late(page, rig, true);
  await expect.poll(() => usine(page).evaluate((el) => el.scrollTop)).toBe(0);
});

test('A strip pushes no field under what is pinned, and no line of a long one', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  const one = places['an order'];
  const rig = await start(page, one);
  const form = await one.reach(page);
  const field = form.getByLabel('Demande');
  await field.fill('Une ligne\n'.repeat(12));
  const head = usine(page).locator('[data-part=factory-head]');
  await put(usine(page), field, head, -30);
  await stays(field, (is) => connected(page, rig, !is));

  await put(usine(page), field, head, 10);
  await late(page, rig, true);
  await expect.poll(() => under(field, head)).toBe(0);
  const there = await topOf(field);
  await late(page, rig, false);
  await expect.poll(() => topOf(field)).toBe(there);
});

test('A strip pushes no answer under the top of its conversation', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 600 });
  const one = places['an answer'];
  const rig = await start(page, one);
  const field = (await one.reach(page)).getByRole('textbox');
  await field.fill('Un mot');
  seedMessages(rig.chat, 6);
  await poll(page);
  await expect(page.getByRole('article').filter({ hasText: 'Tour 5' })).toBeAttached();
  const main = page.getByRole('main');
  const under = async () => (await topOf(field)) - (await topOf(main));
  await main.evaluate((el, by) => (el.scrollTop += by), (await under()) - 10);
  await expect.poll(under).toBe(10);
  await late(page, rig, true);
  await expect.poll(under).toBe(0);
});

/** Once the answer has left the view, the works stay under the pointer, as before. */
for (const shows of [true, false])
  test(`${shows ? 'an answer from the day stays where the owner writes it' : 'the works stay under the pointer, far under an answer,'} when what stops it comes between them`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 600 });
    const one = places['an answer from the day'];
    await start(page, one);
    const field = (await one.reach(page)).getByRole('textbox');
    const work = page.locator('[data-part=works] [data-item]').first();
    await field.click();
    await work.hover();
    await page.locator('[data-part=day]').evaluate((el, by) => (el.scrollTop += by), (await topOf(field)) - (shows ? 300 : -300));
    const still = shows ? field : work;
    const there = await topOf(still);
    await page.evaluate(() => {
      Storage.prototype.setItem = () => {
        throw new DOMException('full', 'QuotaExceededError');
      };
      document.execCommand('insertText', false, 'Un mot');
    });
    await expect(unkept(page)).toHaveCount(1);
    await expect.poll(() => topOf(still)).toBe(there);
  });

/** Its middle is under the end of what shows: it holds nothing, and the hand holds the works. */
test('the works stay under the finger while less than half of an answer shows over them', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  const one = places['an answer from the day'];
  const rig = await start(page, one);
  const field = (await one.reach(page)).getByRole('textbox');
  await field.fill('Une ligne\n'.repeat(5));
  await page.setViewportSize({ width: 1280, height: 420 });
  const day = page.locator('[data-part=day]');
  const over = () =>
    field.evaluate((el) => {
      const { top, height } = el.getBoundingClientRect();
      return Math.round(el.closest('[data-part=day]')!.getBoundingClientRect().bottom - top - height / 2);
    });
  await day.evaluate((el, by) => (el.scrollTop += by), -10 - (await over()));
  await expect.poll(async () => Math.abs((await over()) + 10)).toBeLessThan(2);
  const works = page.locator('[data-part=works]');
  await works.dispatchEvent('touchstart', { changedTouches: [{ identifier: 0, clientX: 0, clientY: 0 }] });
  await stays(works, (is) => late(page, rig, is));
});

test('A box that is only checked does not take its page down under a strip', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 410 });
  const rig = await open(page, lists, true, true);
  await visit(page, 'Mes PR');
  await page.getByRole('checkbox', { name: 'Dernière heure' }).focus();
  await late(page, rig, true);
  await expect.poll(() => page.getByRole('main').evaluate((el) => el.scrollTop)).toBe(0);
});

test('What the owner reads stays there too, far under what they write', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  const one = places['an order'];
  const rig = await start(page, one);
  const form = await one.reach(page);
  await form.getByLabel('Demande').fill('Une ligne\n'.repeat(12));
  /** To its end, or that far from it. */
  const down = (from = 0) => usine(page).evaluate((el, from) => (el.scrollTop = el.scrollHeight - el.clientHeight - from), from);
  const last = form.getByLabel('À ne pas changer');
  await down(20);
  await stays(last, (is) => connected(page, rig, !is));

  /** They go there while it is said, and the page ends higher once it no longer is. */
  await usine(page).evaluate((el) => (el.scrollTop = 0));
  await connected(page, rig, false);
  await down();
  const there = await topOf(last);
  await connected(page, rig, true);
  await expect.poll(() => topOf(last)).toBe(there);
});

test('What the owner reads stays there too, over what they write to an agent', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 300 });
  const one = places['a message to an agent'];
  const rig = await start(page, one);
  const talk = await one.reach(page);
  await talk.getByRole('textbox').fill('Un mot');
  await talk.locator('[data-part=subject]').evaluate((el) => (el.scrollTop = 0));
  await stays(talk.locator('[data-target=top]'), (is) => connected(page, rig, !is));
});

test('What the owner reads stays there too, in a dialog, over what they write and once they left it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  const one = places['a check'];
  const rig = await start(page, one);
  const dialog = await one.reach(page);
  const [, read, field] = Object.keys(one.texts).map((text) => dialog.getByLabel(text));
  const middle = (el: Element) => el.scrollIntoView({ block: 'center' });
  await field.fill('Un mot');
  for (const left of [false, true]) {
    await field.evaluate(middle);
    await topOf(field);
    if (left) await field.blur();
    await read.evaluate(middle);
    await stays(read, (is) => connected(page, rig, !is));
  }
});

test('What the owner reads stays there too, in the conversation under their answer', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 600 });
  const one = places['an answer'];
  const rig = await start(page, one);
  await (await one.reach(page)).getByRole('textbox').fill('Un mot');
  seedMessages(rig.chat, 6);
  await poll(page);
  const last = page.getByRole('article').filter({ hasText: 'Tour 5' });
  await last.evaluate((el) => (el.closest('main')!.scrollTop += el.getBoundingClientRect().top - 200));
  await stays(last, (is) => connected(page, rig, !is));
});

/** What the daemon makes of the next messages: it takes them, unless it `answers` something else first. */
function takes({ chat }: Rig, answers: Promise<string | undefined>) {
  const { handle } = chat;
  chat.handle = (q) => (q.message || q['agent-message']?.message ? answers.then((reason) => reason ?? handle(q)) : handle(q));
}

for (const name of ['a message to Fleet', 'a message to an agent']) {
  const one = places[name];
  const writes = async (page: Page) => (await one.reach(page)).getByRole('textbox');

  for (const [what, reason, after] of [
    ['received', undefined, 'Demain, Puis préviens-moi.'],
    ['refused', 'rejected', 'Classe le dossier.\n\nDemain, Puis préviens-moi.'],
  ] as const)
    test(`what is typed while ${name} leaves goes on once it is ${what}`, { tag: '@flow' }, async ({ page }) => {
      let answer!: (reason?: string) => void;
      takes(await start(page, one), new Promise((done) => (answer = done)));
      const field = await writes(page);
      await field.fill('Classe le dossier.');
      await field.press('Enter');
      await expect(field).toHaveValue('');
      await page.keyboard.type('Puis préviens-moi.');
      await page.keyboard.press('Enter');
      await expect(field, 'it waits for the first one').toHaveValue('Puis préviens-moi.');
      await caretAt(field, 0);
      answer(reason);
      await expect(page.getByText('Envoi…')).toHaveCount(0);
      if (reason) await expect(field).toHaveValue(/^Classe/);
      await page.keyboard.type('Demain, ');
      await expect(field).toHaveValue(after);
    });

  test(`what is typed while ${name} leaves is there after a reload`, { tag: '@flow' }, async ({ page }) => {
    const rig = await start(page, one);
    const { handle } = rig.chat;
    rig.chat.handle = (q) => {
      const taken = handle(q);
      return q.message || q['agent-message']?.message ? (new Promise(() => {}) as never) : taken;
    };
    const field = await writes(page);
    await field.fill('Classe le dossier.');
    await field.press('Enter');
    await expect(field).toHaveValue('');
    await page.keyboard.type('Puis préviens-moi.');
    await page.reload();
    await expect(await writes(page)).toHaveValue('Puis préviens-moi.');
    await expect(page.getByText('Classe le dossier.', { exact: true })).toHaveCount(1);
  });

  for (const arrived of [true, false])
    test(`what is typed while the answer to ${name} is lost goes on, when it ${arrived ? 'arrived' : 'did not'}`, { tag: '@flow' }, async ({ page }) => {
      const { chat } = await start(page, one);
      const { handle } = chat;
      let fall!: () => void;
      const falls = new Promise<void>((done) => (fall = done));
      let down = false;
      chat.handle = (q) => {
        if (!q.message && !q['agent-message']?.message) return down ? 'timeout' : handle(q);
        if (arrived) handle(q);
        return falls.then(() => ((down = true), 'timeout')) as never;
      };
      const field = await writes(page);
      await field.fill('Classe le dossier.');
      await field.press('Enter');
      await expect(field).toHaveValue('');
      await page.keyboard.type('Puis préviens-');
      fall();
      await expect(page.getByText(/^Envoi à vérifier/)).toBeVisible();
      await page.keyboard.type('moi.');
      await page.keyboard.press('Enter');
      await expect(field, 'no letter is lost, and it waits').toHaveValue('Puis préviens-moi.');
      await expect(page.getByText('Classe le dossier.', { exact: true }), 'the message stays where it was sent').toHaveCount(1);
      chat.handle = handle;
      await page.getByRole('button', { name: /^Vérifier (l’envoi|le reçu)$/ }).click();
      if (!arrived) await page.getByRole('button', { name: /^(Reprendre le brouillon|Réessayer le même envoi)$/ }).click();
      await expect(page.getByText(/^Envoi à vérifier|^Aucun reçu/)).toHaveCount(0);
      await expect(field, 'the next letter is for it').toBeFocused();
      await page.keyboard.type(' Merci.');
      const back = !arrived && name === 'a message to Fleet' ? 'Classe le dossier.\n\n' : '';
      await expect(field).toHaveValue(back + 'Puis préviens-moi. Merci.');
    });

  test(`what is typed when the connection falls with ${name} goes on`, { tag: '@flow' }, async ({ page }) => {
    const rig = await start(page, one);
    const { handle } = rig.chat;
    let fall!: () => void;
    const falls = new Promise<void>((done) => (fall = done));
    rig.chat.handle = (q) => (q.message || q['agent-message']?.message ? falls.then(() => handle(q) && 'timeout') : handle(q)) as never;
    const field = await writes(page);
    await field.fill('Classe le dossier.');
    await field.press('Enter');
    await expect(field).toHaveValue('');
    await page.keyboard.type('Puis préviens-');
    fall();
    await connected(page, rig, false);
    await page.keyboard.type('moi.');
    await page.keyboard.press('Enter');
    await expect(field).toHaveValue('Puis préviens-moi.');
    await connected(page, rig, true);
    await expect(page.getByText('À vérifier', { exact: true }).filter({ visible: true })).toHaveCount(0);
    await expect(page.getByText('Classe le dossier.', { exact: true })).toHaveCount(1);
    await page.keyboard.type(' Merci.');
    await expect(field).toHaveValue('Puis préviens-moi. Merci.');
  });

  test(`what is typed while ${name} is to verify says that this device keeps nothing more`, { tag: '@flow' }, async ({ page }) => {
    takes(await start(page, one), Promise.resolve('timeout'));
    const field = await writes(page);
    await field.fill('Classe le dossier.');
    await field.press('Enter');
    await expect(page.getByText(/^Envoi à vérifier/)).toBeVisible();
    await page.evaluate(() => {
      Storage.prototype.setItem = () => {
        throw new DOMException('full', 'QuotaExceededError');
      };
    });
    await field.pressSequentially('Puis');
    await expect(page.getByText(/Le brouillon ne sera pas conservé|Brouillon en mémoire uniquement/)).toBeVisible();
  });

  test(`what is typed while ${name} leaves joins what another window wrote there since, once it is refused`, { tag: '@flow' }, async ({ page }) => {
    let answer!: (reason?: string) => void;
    takes(await start(page, one), new Promise((done) => (answer = done)));
    const field = await writes(page);
    await field.fill('Classe le dossier.');
    await field.press('Enter');
    await expect(field).toHaveValue('');
    await page.keyboard.type('Puis préviens-moi.');
    await page.evaluate(() => {
      for (const key of Object.keys(localStorage))
        if (localStorage.getItem(key) === 'Classe le dossier.') localStorage.setItem(key, 'Range le dossier.');
    });
    answer('rejected');
    await expect(field).toHaveValue('Range le dossier.\n\nPuis préviens-moi.');
  });

  test(`what is typed while ${name} leaves is counted, and stays on a device that is full`, { tag: '@flow' }, async ({ page }) => {
    let answer!: (reason?: string) => void;
    takes(await start(page, one), new Promise((done) => (answer = done)));
    const field = await writes(page);
    await field.fill('Classe le dossier.');
    await field.press('Enter');
    await expect(field).toHaveValue('');
    await field.fill('a'.repeat(8192 + 12));
    await expect(page.getByText('12 caractères de trop, 8 Ko au plus')).toBeVisible();
    const next = 'Puis préviens-moi. '.repeat(60);
    await field.fill(next);
    await expect(unkept(page)).toHaveCount(0);
    await page.evaluate(() => {
      const { setItem } = Storage.prototype;
      const used = () => Object.entries(localStorage).join('').length;
      const most = used();
      Storage.prototype.setItem = function (key, value) {
        const before = this.getItem(key);
        setItem.call(this, key, value);
        if (used() <= most) return;
        if (before === null) this.removeItem(key);
        else setItem.call(this, key, before);
        throw new DOMException('full', 'QuotaExceededError');
      };
    });
    await field.pressSequentially('Merci.');
    await expect(unkept(page)).toHaveCount(1);
    answer('rejected');
    await expect(field).toHaveValue(`Classe le dossier.\n\n${next}Merci.`);
    await page.reload();
    await expect(await writes(page)).toHaveValue(`Classe le dossier.\n\n${next}Merci.`);
  });
}

for (const found of ['by the check', 'later'])
  test(`The receipt of a message to Fleet that is found ${found} ${found === 'later' ? 'takes no focus' : 'gives the field the next letter'}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const { handle } = rig.chat;
    let answer!: () => void;
    const answers = new Promise<void>((done) => (answer = done));
    rig.chat.handle = (q) =>
      (q.message
        ? handle(q) && 'timeout'
        : q.operation
          ? answers.then(() => (found === 'later' ? 'timeout' : handle(q)))
          : handle(q)) as never;
    const field = page.getByRole('textbox', { name: 'Message à Fleet' });
    await field.fill('Classe le dossier.');
    await field.press('Enter');
    const check = page.getByRole('button', { name: /^Vérifi/ });
    await check.click();
    await check.evaluate((button) => button.blur());
    answer();
    if (found === 'later') {
      await expect(check).not.toHaveAttribute('data-waiting');
      rig.chat.handle = handle;
      await poll(page);
    }
    await expect(page.getByText(/^Envoi à vérifier/)).toHaveCount(0);
    await expect(found === 'later' ? page.locator('body') : field).toBeFocused();
  });

test('A message to Fleet whose receipt another window found is not given back to send', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const { handle } = rig.chat;
  rig.chat.handle = (q) => (q.message ? handle(q) && 'timeout' : q.operation ? 'timeout' : handle(q));
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.fill('Classe le dossier.');
  await field.press('Enter');
  await expect(page.getByText(/^Envoi à vérifier/)).toBeVisible();
  await page.keyboard.type('Puis préviens-moi.');
  await page.evaluate(() => {
    for (const key of Object.keys(localStorage)) if (/:global:(pending|draft|about:draft)$/.test(key)) localStorage.removeItem(key);
  });
  await poll(page);
  await expect(page.getByText(/^Envoi à vérifier/)).toHaveCount(0);
  await expect(field).toHaveValue('Puis préviens-moi.');
  await expect(page.getByText('Classe le dossier.', { exact: true })).toHaveCount(1);
});

for (const [how, what] of [
  ['refused', { refusal: 'order suspend refused: order export is closed' }],
  ['left without an answer', { failure: 'timeout' }],
] as const)
  test(`the reason of an act that is ${how} waits for the next try, and goes once it is done`, { tag: '@flow' }, async ({ page }) => {
    const { chat } = await factory(page);
    const question = await ends(page, 'Suspendre…');
    await question.getByLabel('Pourquoi').fill('Après la livraison.');
    Object.assign(chat.factory, what);
    await question.getByRole('button', { name: 'Suspendre' }).click();
    await expect(question.getByRole('alert')).toBeVisible();
    Object.assign(chat.factory, { refusal: undefined, failure: undefined });
    if ('failure' in what) await question.getByRole('button', { name: 'Vérifier l’envoi' }).press('Enter');
    await question.getByRole('button', { name: 'Annuler' }).press('Enter');
    await (await other(page, 'Suspendre…')).click();
    await expect(question.getByLabel('Pourquoi')).toHaveValue('Après la livraison.');
    await question.getByRole('button', { name: 'Suspendre' }).click();
    const resume = act(page).getByRole('button', { name: 'Reprendre' });
    /** The list enables Resume and the closing dialog uncovers it. */
    await resume.click({ trial: true });
    /** A question that leaves by itself takes what is pressed for 300 ms. */
    await page.waitForTimeout(300);
    await resume.press('Enter');
    await expect(resume).toHaveCount(0);
    await (await other(page, 'Suspendre…')).click();
    await expect(question.getByLabel('Pourquoi')).toHaveValue('');
  });

for (const on of ['a computer', 'a phone'])
  test(`${on} ${on === 'a phone' ? 'helps with prose' : 'changes no word'}, and leaves names and paths alone`, { tag: '@flow' }, async ({ page }) => {
    if (on === 'a phone') await pocket(page);
    await factory(page);
    /** What the keyboard is told, null where it does as it likes. */
    const told = (field: Locator) =>
      field.evaluate((el: HTMLElement) => [el.spellcheck, ...['autocorrect', 'autocapitalize', 'autocomplete'].map((name) => el.getAttribute(name))]);
    const prose = on === 'a phone' ? [true, null, null, null] : [false, 'off', null, null];
    const verbatim = [false, 'off', 'none', 'off'];
    expect(await told(page.getByLabel('Message à Fleet'))).toEqual(prose);
    const form = await newOrder(page);
    expect(await told(form.getByLabel('Demande'))).toEqual(prose);
    await form.getByLabel('Demande').fill('Réparer la page');
    expect(await told(await rename(form))).toEqual(verbatim);
    const line = await places['the line of a project'].reach(page);
    expect(await told(line.getByLabel('Consignes pour l’agent'))).toEqual(prose);
    expect(await told(line.getByLabel('Nom de l’étape 1'))).toEqual(verbatim);
    expect(await told(line.getByLabel('Fichiers et dossiers réservés'))).toEqual(verbatim);
    await page.keyboard.press('Control+k');
    expect(await told(page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox'))).toEqual(verbatim);
    await page.keyboard.press('Escape');
    const check = await places['a check'].reach(page);
    await check.getByLabel(/^Joindre deux captures/).check();
    expect(await told(check.getByLabel('Données identiques utilisées'))).toEqual(verbatim);
  });

for (const name of ['a message to Fleet', 'a message to an agent'])
  test(`a letter in ${name} costs one layout, and styles nothing else`, { tag: '@flow' }, async ({ page }) => {
    await start(page, places[name]);
    const field = (await places[name].reach(page)).getByRole('textbox');
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Performance.enable');
    const layouts = async () => (await cdp.send('Performance.getMetrics')).metrics.find(({ name }) => name === 'LayoutCount')!.value;
    await field.fill('Un mot');
    const type = async () => {
      const before = await layouts();
      await field.pressSequentially('a'.repeat(20));
      expect((await layouts()) - before).toBeLessThan(40);
    };
    await type();
    await field.fill('Une ligne\n'.repeat(40));
    await expand(page.locator('.composer-box')).click();
    await type();
    /** A text written in the document too wakes each rule that looks at what the page holds. */
    expect(await field.evaluate((el: HTMLTextAreaElement) => el.defaultValue)).toBe('');
  });

/** The box of a message, as one finds it: that of an agent waits for a press. */
const found: Record<string, (page: Page) => Promise<Locator>> = {
  'a message to Fleet': async (page) => page.locator('[data-part=composer] .composer-box'),
  async 'a message to an agent'(page) {
    const list = await every(page);
    await list.getByRole('listitem').getByRole('button').filter({ hasText: 'Iris' }).first().click();
    return beside(page).locator('.composer-box');
  },
};
/** Its edges, where its words start, then its act and the sign of its key, from its right end and its foot. */
const shape = (box: Locator) =>
  box.evaluate((el) => {
    const { left, top, right, bottom } = el.getBoundingClientRect();
    const words = el.querySelector('textarea, .at-rest')!;
    const from = words.getBoundingClientRect();
    const { paddingLeft, paddingTop, fontSize, lineHeight } = getComputedStyle(words);
    const row = el.lastElementChild!;
    const off = (one: Element) => {
      const at = one.getBoundingClientRect();
      return [right - at.right, bottom - at.bottom, at.width, at.height].map(Math.round);
    };
    return {
      box: [left, top, right, bottom].map(Math.round),
      words: [from.left + parseFloat(paddingLeft) - left, from.top + parseFloat(paddingTop) - top].map(Math.round),
      text: `${fontSize}/${lineHeight}`,
      act: off(row.lastElementChild!),
      key: off([...row.querySelectorAll('.lucide-corner-down-left')].at(-1)!),
    };
  });

/** The text and both scrolls in the same frame. */
const writing = (field: Locator) => field.evaluate((el: HTMLTextAreaElement) => {
  const box = el.closest('.composer-box')!;
  const page = box.closest('.scroller')!;
  const head = page.querySelector('.order-who');
  const { top, bottom } = box.getBoundingClientRect();
  return {
    text: el.value, caret: el.selectionStart, end: el.selectionEnd, focused: el === document.activeElement,
    talk: page.scrollTop, scroll: el.scrollTop, bottom, gap: Math.round(top - (head ?? page).getBoundingClientRect()[head ? 'bottom' : 'top']),
  };
});

/**
 * The field that grows lowers the opening, which gives the conversation that room a frame later: where it is read
 * from moves with both. They have settled once each one is as high as the room it was given.
 */
const roomy = (page: Page) =>
  expect
    .poll(() =>
      page.evaluate(() =>
        ['composer', 'opening'].map((part) => {
          const el = [...document.querySelectorAll<HTMLElement>(`[data-part=split] [data-part=${part}]`)].find((el) => el.getClientRects().length)!;
          return el.offsetHeight - parseFloat(el.closest<HTMLElement>('[data-part=split]')!.style.getPropertyValue(`--${part}`));
        }),
      ),
    )
    .toEqual([0, 0]);

const expand = (box: Locator) => box.getByRole('button', { name: 'Agrandir le champ' });
const reduce = (box: Locator) => box.getByRole('button', { name: 'Réduire le champ' });

for (const name of [...Object.keys(found), 'a message beside an order'])
  test(`a large message keeps the caret and the reading place in ${name}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const order = name === 'a message beside an order';
    if (order) await read(page, checking());
    else await start(page, places[name]);
    const box = (order ? agent(page) : await places[name].reach(page)).locator('.composer-box');
    const field = box.getByRole('textbox');
    await field.fill('😀'.repeat(150));
    await expect(expand(box)).toBeHidden();
    await field.press('a');
    await expect(expand(box)).toBeVisible();
    await field.fill('Un\nDeux');
    await expect(expand(box)).toBeHidden();
    await field.fill('Un\nDeux\nTrois');
    await expect(expand(box)).toBeVisible();
    const text = 'Une ligne\n'.repeat(65) + 'La fin';
    await field.fill(text);
    await field.press('ArrowUp');
    await expect.poll(() => lines(field)).toBe(8);
    await expect.poll(() => field.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    for (const at of [590, 90]) {
      await caretAt(field, at);
      await scrolls(field, (at / 10 - 4) * 24);
      await expect.poll(() => writing(field)).toMatchObject({ caret: at, scroll: (at / 10 - 4) * 24, focused: true });
      const before = await writing(field);
      const high = await field.evaluate((el) => el.clientHeight);
      await expand(box).click();
      await expect.poll(() => lines(field)).toBeGreaterThan(16);
      const height = await field.evaluate((el) => el.clientHeight);
      await expect.poll(() => writing(field)).toEqual({ ...before, gap: 12, scroll: Math.max(0, before.scroll + high - height) });
      await field.press('Escape');
      await expect.poll(() => writing(field)).toEqual(before);
    }
  });

test('a large message covers the pinned question, keeps the reply and gives Escape to the list first', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => { board.desktop.chiefFresh = true; }, true, true, {
    prepare(chat) {
      seedMessages(chat, 14);
      chat.turns.at(-1)!.reply = 'Quarante mots. '.repeat(20) + 'Garder le tri ?';
    },
  });
  const box = await found['a message to Fleet'](page);
  const field = box.getByRole('textbox');
  const question = page.locator('[data-part=opening] [data-part=ask-decision]').first();
  await expect(question).toBeVisible();
  await field.fill('La ligne\n'.repeat(40));
  await roomy(page);
  const { talk } = await writing(field);
  expect(talk).toBeGreaterThan(0);
  await expand(box).click();
  await expect(question).toBeHidden();
  await expect(box.locator('[data-part=answers]')).toContainText(/Le Chief.*Garder le tri \?/);
  await expect.poll(() => writing(field)).toMatchObject({ talk });
  await field.fill('');
  await expect(reduce(box)).toBeVisible();
  await field.press('/');
  const list = box.getByRole('listbox');
  await expect(list).toBeInViewport({ ratio: 1 });
  await field.press('Escape');
  await expect(list).toBeHidden();
  await expect(reduce(box)).toBeVisible();
  await field.press('Escape');
  await expect(question).toBeVisible();
  await expect(field).toBeFocused();
  await field.fill('La ligne\n'.repeat(40));
  await expand(box).click();
  await field.press('Enter');
  await expect(field).toHaveValue('');
  await expect(reduce(box)).toBeHidden();
});

test('a large message makes room for an open completion list even when the words need no more height', { tag: '@flow' }, async ({ page }) => {
  await open(page, ({ desktop }) => { desktop.skills = true; }, true, true);
  const box = await found['a message to Fleet'](page);
  const field = box.getByRole('textbox');
  await field.fill('Un\nDeux\nTrois ');
  await field.pressSequentially('/p');
  const list = box.getByRole('listbox');
  await expect(list).toBeVisible();
  await expand(box).click();
  await expect(reduce(box)).toBeVisible();
  await expect.poll(() => list.evaluate((el) => {
    const field = el.parentElement!.querySelector('textarea')!;
    const { paddingTop, lineHeight } = getComputedStyle(field);
    return el.getBoundingClientRect().bottom <= field.getBoundingClientRect().top + parseFloat(paddingTop) + 2 * parseFloat(lineHeight);
  })).toBe(true);
});

test('a large message emptied by hand keeps the field until its file leaves', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = await found['a message to Fleet'](page);
  const field = box.getByRole('textbox');
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  const remove = box.getByRole('button', { name: 'Retirer notes.txt' });
  await expect(remove).toBeVisible();
  await field.fill('Un\nDeux\nTrois');
  await expand(box).click();
  await field.fill('');
  await expect(reduce(box)).toBeVisible();
  await field.press('Enter');
  await expect(remove).toBeHidden();
  await expect(reduce(box)).toBeHidden();
});

test('a large message gives the caret back when its last button leaves', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = await found['a message to Fleet'](page);
  const field = box.getByRole('textbox');
  await field.fill('Un\nDeux\nTrois');
  await expand(box).click();
  await field.fill('');
  await reduce(box).press('Escape');
  await expect(reduce(box)).toBeHidden();
  await expect(field).toBeFocused();
});

test('a large message closes when a command takes its place', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 2) });
  const box = await found['a message to Fleet'](page);
  const field = box.getByRole('textbox');
  await field.fill('Un\nDeux\nTrois');
  await expand(box).click();
  await field.fill('');
  await field.pressSequentially('/clear');
  await expect(box.getByRole('listbox')).toBeVisible();
  await field.press('Enter');
  await expect(field).toHaveValue('');
  await expect(reduce(box)).toBeHidden();
});

test('a large message yields to the day when a key reaches it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 600, height: 800 });
  await open(page, undefined, true, true);
  await today(page).click();
  const box = await found['a message to Fleet'](page);
  await box.getByRole('textbox').fill('Un\nDeux\nTrois');
  await expand(box).click();
  const control = page.locator('#day-pane button:visible').first();
  await control.focus();
  await expect(control).toBeFocused();
  await expect(reduce(box)).toBeHidden();
});

test('a large message rises from the foot and gets out of the way of a control behind it', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 25) });
  const box = await found['a message to Fleet'](page);
  const field = box.getByRole('textbox');
  const previous = page.getByRole('button', { name: 'Messages précédents' });
  await expect(previous).toBeAttached();
  await field.fill('Une ligne\n'.repeat(40));
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await expand(box).evaluate((el: HTMLButtonElement) => {
    el.click();
    for (const move of document.getAnimations()) if (!(move instanceof CSSAnimation)) move.pause();
  });
  const foot = page.locator('[data-part=composer]');
  await expect(page.locator('[data-part=opening] [data-part=ask-decision]').first()).toBeVisible();
  await expect(box.locator('[data-part=rising-edge]')).toBeVisible();
  await expect.poll(() => foot.evaluate((el) =>
    el.getAnimations().some(({ effect }) => {
      const frames = (effect as KeyframeEffect).getKeyframes();
      return frames[0].clipPath === 'inset(0px)' && String(frames.at(-1)?.clipPath).includes('-');
    }),
  )).toBe(true);
  await page.evaluate(() => document.getAnimations().forEach((move) => { if (move.effect!.getComputedTiming().endTime !== Infinity) move.finish(); }));
  await expect.poll(() => foot.evaluate((el) => getComputedStyle(el.closest('.scroller')!).overflowY)).toBe('hidden');
  await previous.focus();
  await expect(reduce(box)).toBeHidden();
  await expect(previous).toBeFocused();
});

for (const [name, find] of Object.entries(found)) {
  test(`the box of ${name} has one shape, empty, opened and written in, and grows upwards by whole lines`, { tag: '@flow' }, async ({ page }) => {
    await start(page, places[name]);
    const box = await find(page);
    await expect(box).toBeVisible();
    const rest = await shape(box);
    const [left, top, right, bottom] = rest.box;
    expect(rest, 'its words, one line and its act').toMatchObject({ words: [12, 12], text: '16px/24px', act: [8, 8, 32, 32], key: [46, 17, 14, 14] });
    expect(bottom - top).toBe(80);
    if (name === 'a message to an agent') {
      const fleet = await shape(await found['a message to Fleet'](page));
      expect({ ...fleet, box: fleet.box.map((edge, i) => (i % 2 ? edge : rest.box[i])) }, 'one for all').toEqual(rest);
    }
    await box.click({ position: { x: 40, y: 20 } });
    const field = box.getByRole('textbox');
    await expect(field).toBeFocused();
    expect(await shape(box)).toEqual(rest);
    await page.keyboard.type('Garde le tri');
    expect(await shape(box)).toEqual(rest);
    for (const more of [1, 2, 7]) {
      await field.fill('Une ligne\n'.repeat(more) + 'La derniere');
      await expect.poll(() => shape(box), `${more + 1} lines`).toEqual({ ...rest, box: [left, top - more * 24, right, bottom] });
    }
    await field.fill('Une ligne\n'.repeat(20) + 'La derniere');
    await expect.poll(() => shape(box), 'eight at most').toEqual({ ...rest, box: [left, top - 7 * 24, right, bottom] });
  });

  test(`${name} shows the key that sends it, how to start a line once it is no longer short, and moves nothing for that`, { tag: '@flow' }, async ({ page }) => {
    const skills = ({ desktop }: Reading) => {
      desktop.skills = true;
      for (const { pane } of desktop.missions.flatMap(({ members }) => members)) if (pane) pane.harness = 'codex';
    };
    const fleet = name === 'a message to Fleet';
    const rig = fleet ? await open(page, skills, true, true) : await day(page, { ...morning(), adjust: skills });
    const box = (await places[name].reach(page)).locator('.composer-box');
    const field = box.getByRole('textbox');
    const key = box.locator('[data-part=key] > svg');
    const line = box.getByText('à la ligne');
    const row = async () => (({ act, key }) => ({ act, key }))(await shape(box));
    const rest = await row();
    /** What the owner reads there: the key, and the other one. */
    const says = async (text: string, sends: boolean, starts: boolean) => {
      await field.fill(text);
      await expect(key, `${Array.from(text).length} characters`).toBeVisible({ visible: sends });
      await expect(line, `${Array.from(text).length} characters`).toBeVisible({ visible: starts });
      expect(await row()).toEqual(rest);
    };
    await says('', true, false);
    await says('a'.repeat(40), true, false);
    await says('a'.repeat(41), true, true);
    await expect(line).toHaveText(/^(Maj|⇧)\s*à la ligne$/);
    await says('a'.repeat(150), true, true);
    await says('a'.repeat(151), true, false);
    await says('😀'.repeat(40), true, false);
    await says('😀'.repeat(150), true, true);
    await says('a'.repeat(60) + '\n', true, false);
    await says('a'.repeat(8193), false, false);
    await says('a'.repeat(60), true, true);

    await field.fill('');
    await field.press('/');
    const list = page.getByRole('listbox', { name: 'Commandes et skills' });
    await expect(list).toBeVisible();
    await expect(key, 'Enter takes the one that is chosen').toBeHidden();
    await page.keyboard.type(fleet ? 'pr' : 'plan-implement');
    await expect(list).toBeVisible();
    await expect(key, 'the name is whole: it leaves as it is').toBeVisible();
    await field.press('ArrowDown');
    await expect(key).toBeHidden();
    await field.press('Escape');
    await expect(list).toHaveCount(0);
    await expect(key).toBeVisible();
    await field.fill('a'.repeat(60) + ' /p');
    await expect(list).toBeVisible();
    for (const one of [key, line]) await expect(one).toBeHidden();

    await field.fill('a'.repeat(60));
    for (const one of [key, line]) await expect(one).toBeVisible();
    if (fleet) await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
    await connected(page, rig, false);
    for (const one of [key, line]) await expect(one, 'it would send nothing').toBeHidden();
    expect(await row()).toEqual(rest);
    await field.fill('');
    await expect(key, 'a file alone is a message too').toBeVisible({ visible: !fleet });
    await connected(page, rig, true);
    await expect(key).toBeVisible();
  });

  test(`a press beside the text of ${name} writes in it, at the letter that is nearest`, { tag: '@flow' }, async ({ page }) => {
    await start(page, places[name]);
    const box = (await places[name].reach(page)).locator('.composer-box');
    const field = box.getByRole('textbox');
    await field.fill('Une ligne\nDeux mots');
    const { width, height } = (await box.boundingBox())!;
    /** On each side of a line, and in the row under them, which leaves the owner where they were. */
    const beside = [{ x: 3, y: 48 }, { x: width - 4, y: 48 }, { x: width / 2, y: height - 4 }];
    for (const [i, position] of beside.entries()) {
      await field.blur();
      await box.click({ position });
      await expect(field).toBeFocused();
      await page.keyboard.type(`${i}`);
    }
    await expect(field).toHaveValue('Une ligne\n0Deux mots12');
    await field.evaluate((el) => void el.addEventListener('blur', () => el.setAttribute('data-left', '')));
    for (const position of beside) await box.click({ position });
    await expect(field, 'pressed while they write, it takes nothing from them').not.toHaveAttribute('data-left');
  });
}

test('In a narrower column a message to Fleet gives up how to start a line, then its key, whole each time, before the name of who reads', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 900 });
  await open(page, undefined, true, true);
  const box = await found['a message to Fleet'](page);
  await box.getByRole('textbox').fill('a'.repeat(60));
  const states = await box.evaluate((el: HTMLElement) => {
    /** How much of it is in what clips it. */
    const seen = (one: Element) => {
      const [part, clip] = [one, one.parentElement!].map((each) => each.getBoundingClientRect());
      const wide = Math.min(part.right, clip.right + 1) - Math.max(part.left, clip.left - 1);
      const high = Math.min(part.bottom, clip.bottom + 1) - Math.max(part.top, clip.top - 1);
      return wide <= 1 || high <= 1 ? 'none' : wide >= part.width && high >= part.height ? 'whole' : 'part';
    };
    const [line, key, name] = [':scope > :last-child > span > span', '[data-part=key] > svg', '[data-part=profile-picker] .truncate'].map((one) => el.querySelector(one)!);
    const all = Array.from({ length: 300 }, (_, i) => {
      el.style.width = 480 - i + 'px';
      return [seen(line), seen(key), name.scrollWidth > name.clientWidth ? 'part' : 'whole'].join(' ');
    });
    el.style.width = '';
    return all;
  });
  expect(states.filter((state, i) => state !== states[i - 1])).toEqual(['whole whole whole', 'none whole whole', 'none none whole', 'none none part']);
  await page.getByRole('separator', { name: 'Largeur de la première colonne' }).hover();
  await page.mouse.down();
  await page.mouse.move(0, 450);
  await page.mouse.up();
  const { width } = (await box.boundingBox())!;
  expect(states[480 - Math.floor(width)], `the narrowest that the owner makes it, ${width} px`).toBe('none whole whole');
});

for (const [name, mimeType] of [['notes.txt', 'text/plain'], ['plan.png', 'image/png']])
  test(`what is typed once ${name} is taken away goes on in the message`, { tag: '@flow' }, async ({ page }) => {
    const one = places['a message to Fleet'];
    await start(page, one);
    const field = (await one.reach(page)).getByRole('textbox');
    await field.fill('Regarde');
    await page.locator('input[type=file]').setInputFiles({ name, mimeType, buffer: Buffer.from('x') });
    await page.getByRole('button', { name: `Retirer ${name}` }).click();
    await page.keyboard.type(' plutôt ceci.');
    await expect(field).toHaveValue('Regarde plutôt ceci.');
  });

/** Counts the components that React draws, as its own tools do, and the boxes that the page measures. */
const counted = (page: Page) =>
  page.addInitScript(() => {
    interface Fiber { tag: number; flags: number; child: Fiber | null; sibling: Fiber | null; alternate: Fiber | null }
    const add = () => Object.assign(window, { done: Reflect.get(window, 'done') + 1 });
    const { getBoundingClientRect } = Element.prototype;
    Element.prototype.getBoundingClientRect = function () {
      add();
      return getBoundingClientRect.call(this);
    };
    const visit = (fiber: Fiber) => {
      if ([0, 11, 15].includes(fiber.tag) && fiber.flags & 1) add();
      if (fiber.alternate?.child !== fiber.child) for (let one = fiber.child; one; one = one.sibling) visit(one);
    };
    const onCommitFiberRoot = (_: number, root: { current: Fiber }) => visit(root.current);
    const tools = { supportsFiber: true, inject: () => 1, checkDCE() {}, onCommitFiberRoot, onCommitFiberUnmount() {}, onPostCommitFiberRoot() {} };
    Object.assign(window, { done: 0, __REACT_DEVTOOLS_GLOBAL_HOOK__: tools });
  });
/** What a letter costs within a text: the least of a few, since the board can come again under the others. */
async function cost(field: Locator) {
  const count = () => field.evaluate(() => Reflect.get(window, 'done') as number);
  const each: number[] = [];
  await field.fill('Un mot');
  await field.press('ArrowLeft');
  for (let i = 0; i < 10; i++) {
    const before = await count();
    await field.press('a');
    each.push((await count()) - before);
  }
  return Math.min(...each);
}

test('A letter to Fleet costs as much under a long talk as under none', { tag: '@flow' }, async ({ page }) => {
  await counted(page);
  const { chat } = await open(page, undefined, true, true);
  const field = page.getByLabel('Message à Fleet');
  const alone = await cost(field);
  expect(alone).toBeGreaterThan(0);
  seedMessages(chat, 20);
  const answer = { thread: 't0', asker: 'iris', question: 'On garde la carte ?', answer: 'Oui.', state: 'delivered' } as const;
  chat.state.answers = chat.turns.map(({ sent }, i) => ({ ...answer, id: 'a' + i, decision: 'a' + i, at: new Date(sent + 1).toISOString() }));
  await page.reload();
  await expect(page.locator('[data-part=message], [data-part=answered]')).toHaveCount(40);
  expect(await cost(field)).toBeLessThan(alone + 10);
});

test('A letter to an agent costs as much under all its work as under none', { tag: '@flow' }, async ({ page }) => {
  await counted(page);
  const at = Date.parse('2026-12-16T07:00:00Z');
  const work = Array.from({ length: 30 }, (_, i) => ({ thread: 't0', id: 'l' + i, source: 'agent' as const, at: at + i, text: 'Étape ' + i }));
  await day(page, { ...morning(), prepare: (chat) => void chat.stream.push(...work) });
  const field = (await places['a message to an agent'].reach(page)).getByRole('textbox');
  const alone = await cost(field);
  expect(alone).toBeGreaterThan(0);
  await beside(page).locator('[data-target=fold]').click();
  const last = beside(page).getByText('Étape 28', { exact: true });
  await last.scrollIntoViewIfNeeded();
  await expect(last).toBeInViewport();
  expect(await cost(field)).toBeLessThan(alone + 10);
});

test('A letter to the agent of an order costs as much under its whole thread as under its last words', { tag: '@flow' }, async ({ page }) => {
  await counted(page);
  const work = Array.from({ length: 30 }, (_, i) => ({ thread: 't0', id: 'l' + i, source: 'agent' as const, at: now + i, text: 'Étape ' + i }));
  await read(page, ready(), { prepare: (chat) => void chat.stream.push(...work) });
  const field = agent(page).getByRole('textbox');
  const alone = await cost(field);
  expect(alone).toBeGreaterThan(0);
  await agent(page).getByRole('button', { name: 'Échange', exact: true }).click();
  await expect(agent(page).getByText('Étape 28', { exact: true })).toBeVisible();
  expect(await cost(field)).toBeLessThan(alone + 10);
});

test('A letter typed as its field gets wider leaves it as high as its text', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const field = page.getByLabel('Message à Fleet');
  const height = () => field.evaluate((el) => el.clientHeight);
  const line = await height();
  await field.evaluate((el) => void (el.style.width = '10rem'));
  await field.fill('Un message qui tient sur une seule ligne');
  await expect.poll(height).toBeGreaterThan(line);
  /** Both within one frame: the size of the field is told to nobody in between. */
  await field.evaluate((el) => {
    el.style.width = '';
    document.execCommand('insertText', false, 'a');
  });
  await expect(field).toHaveValue(/lignea$/);
  await expect.poll(height).toBe(line);
});

test('The first letter gives back the lines that the hint of its field took', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const field = page.getByLabel('Message à Fleet');
  const height = () => field.evaluate((el) => el.clientHeight);
  const line = await height();
  await field.evaluate((el) => void (el.style.width = '5rem'));
  await expect.poll(height).toBeGreaterThan(line);
  await field.press('a');
  await expect.poll(height).toBe(line);
});

test('A field is as high as its text once the font of its letters is there', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const field = page.getByLabel('Message à Fleet');
  const height = () => field.evaluate((el) => el.clientHeight);
  const line = await height();
  // These letters have a file of their own, asked for with the first one. What stands in for them is twice as wide.
  await page.addStyleTag({ content: 'textarea { font-family: Geist, monospace !important }' });
  let come!: () => void;
  const font = new Promise<void>((done) => (come = done));
  await page.route('**/geist-latin-ext*.woff2', async (route) => {
    await font;
    await route.fallback();
  });
  await field.fill('ł'.repeat(100));
  await expect.poll(height).toBeGreaterThan(line);
  come();
  await expect.poll(height).toBe(line);
});

for (const [name, text] of [['an answer', 'Autre réponse'], ['a message to Fleet', 'Message à Fleet']])
  test(`a candidate dropped with Escape leaves ${name} as it was`, { tag: '@flow' }, async ({ page }) => {
    await start(page, places[name]);
    const field = (await places[name].reach(page)).getByLabel(text);
    await field.focus();
    await field.dispatchEvent('keydown', { key: 'Escape', keyCode: 229 });
    await expect(field).toBeFocused();
    await field.press('Escape');
    await expect(page.locator('textarea:focus')).toHaveCount(0);
  });

test('Enter in the name of a work keeps it and launches nothing, and still takes a candidate', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page);
  const form = await newOrder(page);
  await form.getByLabel('Demande').fill('Réparer la page');
  const name = await rename(form);
  const goesOn = await name.evaluate((el) =>
    [{ isComposing: true }, { keyCode: 229 }, {}].map((state) =>
      el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true, ...state })),
    ),
  );
  expect(goesOn).toEqual([true, true, false]);
  await expect(form.getByRole('button', { name: /^Nom du travail/ })).toHaveText('reparer-la-page');
  expect(chat.factory.acted).toEqual([]);
  await (await rename(form)).press('Control+Enter');
  await expect.poll(() => chat.factory.acted.filter(({ act }) => act === 'start').length).toBe(1);
});

test('An order that is refused gives its field back to who writes it', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page);
  const form = await newOrder(page);
  const field = form.getByLabel('Demande');
  await field.fill('Réparer la page');
  chat.factory.refusal = 'project web has 2 repos: pass --repo';
  await field.press('Control+Enter');
  await expect(form.getByRole('alert')).toBeVisible();
  await expect(field).toBeFocused();
  await page.keyboard.type(' des tarifs');
  await expect(field).toHaveValue('Réparer la page des tarifs');
});

test('A request keeps the project that it was written for', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page);
  chat.factory.projects = ['web', 'api'];
  await page.reload();
  await (await newOrder(page)).getByLabel('Demande').fill('Réparer la page');
  await page.getByRole('form').getByLabel('Projet').selectOption('web');
  chat.factory.projects = ['api', 'web'];
  await page.reload();
  const form = await newOrder(page);
  await expect(form.getByLabel('Projet')).toHaveValue('web');
  await form.getByLabel('Demande').press('Control+Enter');
  await expect.poll(() => chat.factory.acted.at(-1)).toMatchObject({ act: 'start', project: 'web', task: 'Réparer la page' });
});

test('Ctrl Enter presses the act under a field, not one that came over it', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer, holdRequest } = await result(page);
  await dialog.getByRole('button', { name: 'Préparer la section Vérifications' }).click();
  const sent = holdRequest('proof');
  await dialog.getByRole('button', { name: 'Publier sur la PR' }).click();
  await expect.poll(sent.waiting).toBe(true);
  sent.release('timeout');
  await dialog.getByRole('button', { name: 'Consulter l’opération' }).click();
  await dialog.getByRole('button', { name: 'Retour', exact: true }).click();
  await dialog.getByText('Demander une correction').click();
  peer.flags.late = true;
  await dialog.getByRole('button', { name: 'Revérifier cette demande' }).click();
  const lift = dialog.getByRole('button', { name: 'Relire la PR et lever le blocage' });
  await expect(lift).toBeEnabled();
  await dialog.getByLabel('Ce qui doit changer').fill('Garde le filtre');
  await dialog.getByLabel('Ce qui doit changer').press('Control+Enter');
  await expect.poll(() => peer.flags.correct).toBe(1);
});

test('An enlarged field on a sheet scrolled up after turning does not jump back to the end when reduced', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await read(page, checking());
  const box = agent(page).locator('.composer-box');
  const field = box.getByRole('textbox');
  await field.fill('Un\nDeux\nTrois');
  await expect(expand(box)).toBeVisible();
  const scroller = page.getByRole('region', { name: 'Ordre', exact: true });
  const maxScroll = await scroller.evaluate((el) => el.scrollHeight - el.clientHeight);
  expect(maxScroll).toBeGreaterThan(80);
  await scrolls(scroller, maxScroll);
  await expand(box).click();
  await expect(reduce(box)).toBeVisible();

  // Turn wider so the sheet stands beside the enlarged composer, scroll the sheet up, then turn back and reduce.
  await page.setViewportSize({ width: 920, height: 520 });
  await expect(reduce(box)).toBeVisible();
  await scrolls(scroller, 0);
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(0);
  await page.setViewportSize({ width: 390, height: 844 });
  await reduce(box).click();
  await expect(expand(box)).toBeVisible();
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBeLessThan(50);
});
