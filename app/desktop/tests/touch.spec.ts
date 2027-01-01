import { expect, test, type Locator, type Page, type ViewportSize } from '@playwright/test';
import type { FullOrder } from '../src/factory';
import { afternoon, beside, day, every, night, search } from './beside';
import { order } from './factory';
import { entries } from './queue';
import { afterWorkspaceResize, awake, call, clear, confirm, deaf, draftChoices, filled, find, here, ink, invitation, journal, lines, machine, menu, open, poll, projectPage, seedMessages, today, tool, toProject, tour, unmarked, visit } from './rig';
import { bars, enlarge, finger, goBack, large, pocket, small, unfit } from './phone';
import { act, agent, checking, contested, lineOf, other, read, ready, sheet, worker, works } from './sheet';
import { changed, codeIn, lineIn, pulls, table } from './pull';
import { syntheticProfileOption } from './scenario';

test.use({ ...small, timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const fits = async (page: Page, where: string) => {
  expect.soft(await unfit(page), where).toEqual([]);
  expect.soft(await unmarked(page), where).toEqual([]);
};

const long = 'un_nom_que_rien_ne_coupe_'.repeat(6);
const reply = [
  '| Projet | Branche | État | Relecture | Contrôles | Fusion | Coût |\n| --- | --- | --- | --- | --- | --- | --- |',
  '\n| portail | export-des-factures | prête | acquise | verts | attend | inconnu |\n\n```ts\nexport const nom = "',
  long,
  '";\n```\n\nLe fichier `',
  long,
  '` et https://github.com/atelier/portail/pull/42.',
].join('');

const proposal = (id: string) => ({
  id,
  agent: 'ops',
  project: 'portail',
  tool: 'github.comment',
  args: { repo: 'atelier/portail', number: 42, body: 'Une ligne\n'.repeat(12) + long },
  summary: 'Répondre à la review',
  preconditions: [{ kind: 'pr-open', repo: 'atelier/portail', number: 42 }],
  status: 'pending' as const,
  createdAt: new Date(now - 60_000).toISOString(),
  expiresAt: new Date(now + 3_600_000).toISOString(),
});

/** The one of Usine: the bar has another of the same name. */
const writes = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true }).getByRole('button', { name: 'Nouveau travail' });

type Adjust = Parameters<typeof open>[1];
type Prepare = NonNullable<NonNullable<Parameters<typeof open>[4]>['prepare']>;

const talk = (page: Page, prepare?: Prepare, adjust?: Adjust) =>
  open(page, adjust, true, false, {
    prepare: (chat) => {
      seedMessages(chat, 6);
      chat.turns.at(-1)!.reply = reply;
      prepare?.(chat);
    },
  });

const factory = (page: Page, adjust?: Adjust) =>
  open(page, adjust, true, true, {
    now,
    prepare: ({ factory }) =>
      void Object.assign(factory, {
        enabled: true,
        acts: true,
        expects: true,
        orders: [
          order('export', 'reviewing', now, { title: 'Exporter les factures en CSV', who: 'owner', action: 'answer it' }),
          order('menu', 'ready', now, { title: 'Garder le menu ouvert au clavier', who: 'owner' }),
          order('tva', 'abandoned', now, { title: 'Arrondir la TVA' }),
        ],
      }),
  });

async function requests(page: Page) {
  const rig = await open(page, undefined, true, true, {
    now,
    eligible: false,
    prepare: ({ queue }) => {
      queue.enabled = true;
      queue.items = entries('proposal', 3, now, 'p');
      queue.proposals = Object.fromEntries(['p0', 'p1', 'p2'].map((id) => [id, proposal(id)]));
    },
  });
  await find(page, 'Toutes les demandes');
  const list = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await expect(list.locator('[data-reference]')).toHaveCount(3);
  return { ...rig, list };
}

/** The pages where a change is read: the one of its agent, and the sheet of its order. */
const pages = ['agent', 'order'] as const;
/** So many corrections that wait, on the lines of a change, with what is around them. */
async function corrected(page: Page, where: (typeof pages)[number] = 'agent', count = 2) {
  const files = [table(), changed('ci.yml')];
  if (where === 'agent') {
    const pull = pulls();
    pull.first.files = files;
    await day(page, pull);
    await every(page);
    await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
  } else {
    const { pull } = await works(page, [ready()]);
    pull.files = files;
    await visit(page, 'Usine');
    await lineOf(page, ready().id).tap();
  }
  const on = where === 'agent' ? beside(page) : sheet(page);
  const file = on.locator('[data-row="src/rates.ts"] > details');
  await expect(file).toBeAttached();
  if (!(await file.evaluate((el: HTMLDetailsElement) => el.open))) await file.locator('> summary').tap();
  const line = (number: number) => lineIn(codeIn(on), number);
  const card = (n: number) => on.locator('[data-part=remark]').filter({ has: page.getByRole('textbox', { name: new RegExp(`^Correction ${n},`) }) });
  const foot = (where === 'agent' ? on : agent(page)).locator('.foot');
  for (let n = 1; n <= count; n++) {
    await line(8 + n).tap();
    await expect(card(n).getByRole('textbox')).toBeFocused();
    await page.keyboard.insertText(n > 1 ? 'Rends zéro.' : 'Garde le tri.');
    await page.keyboard.press('Escape');
  }
  return { on, line, card, foot };
}

/** As wide as the small phone, and high enough for three answers to show whole: one press sends them, as `tour` does. */
const tall = { ...small.viewport, height: 1200 };

test('every step of the app fits a phone and a finger', { tag: '@flow' }, async ({ page }) => {
  test.slow();
  await page.setViewportSize(tall);
  await pocket(page);
  await tour(page, (name) => fits(page, name));
});

for (const [held, viewport] of [
  ['upright', small.viewport],
  ['upright, a larger one', large.viewport],
  ['sideways', { width: 780, height: 360 }],
] as const)
  test.describe(`a phone held ${held}`, () => {
    test.use({ viewport });
    test.beforeEach(async ({ page }) => {
      await pocket(page);
      await bars(page);
    });

    test('fits its pages and a finger: the agents', { tag: '@flow' }, async ({ page }) => {
      await day(page, afternoon());
      await fits(page, 'Fleet');
      await menu(page);
      await fits(page, 'menu');
      await page.keyboard.press('Escape');
      await every(page);
      await fits(page, 'subjects');
      await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
      await expect(beside(page).locator('[data-part=head] h2')).toBeVisible();
      await fits(page, 'agent');
    });

    test('fits its pages and a finger: a table and code scroll in their own box', { tag: '@flow' }, async ({ page }) => {
      await talk(page);
      const ex = page.locator('[data-part=open-exchange]');
      if (await ex.isVisible()) await ex.tap();
      const main = page.getByRole('main');
      await expect(main.getByRole('table')).toBeVisible();
      await fits(page, 'conversation');
      const slides = main.locator(':has(> table), pre').evaluateAll((all) => all.map((el) => el.scrollWidth > el.clientWidth));
      expect(await slides).toEqual([true, true]);
      const picker = main.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
      await picker.scrollIntoViewIfNeeded();
      await picker.tap();
      await expect(page.getByRole('option').first()).toBeVisible();
      await fits(page, 'profiles');
    });

    test('fits its pages and a finger: the factory', { tag: '@flow' }, async ({ page }) => {
      await factory(page);
      await visit(page, 'Usine');
      await expect(page.getByRole('list', { name: 'Ordres' })).toBeVisible();
      await fits(page, 'orders');
      for (const name of ['Terminés', /^Projets/]) {
        await page.getByRole('navigation', { name: 'Vues de l’usine' }).getByRole('button', { name }).tap();
        if (typeof name !== 'string') await page.getByRole('menuitem', { name: 'web' }).tap();
        await fits(page, String(name));
      }
      await projectPage(page).getByRole('button', { name: 'Usine' }).tap();
      await writes(page).tap();
      await expect(page.getByRole('form', { name: 'Nouveau travail' })).toBeVisible();
      await fits(page, 'new order');
    });

    for (const text of [1, 2])
      test(`fits its pages and a finger: the sheet of an order${text > 1 ? ', with larger text' : ''}`, { tag: '@flow' }, async ({ page }) => {
        const { chat } = await read(page, ready());
        if (text > 1) await enlarge(page, text);
        await fits(page, 'sheet');
        const merge = act(page).getByRole('link', { name: 'Fusionner #241' });
        await expect.poll(() => merge.evaluate((el) => innerHeight - 24 - el.getBoundingClientRect().bottom), 'over the bar of gestures').toBeGreaterThanOrEqual(0);
        await expect(merge).toBeInViewport({ ratio: 1 });
        await act(page).getByRole('button', { name: 'Prêt à fusionner' }).tap();
        await fits(page, 'what its act stands on');
        await expect(merge).toBeInViewport({ ratio: 1 });
        await act(page).getByRole('button', { name: /^Écrire à son agent/ }).tap();
        await fits(page, 'its talk');
        await agent(page).getByRole('button', { name: 'Fermer l’échange' }).tap();
        await (await other(page, 'Temps et jetons')).tap();
        await fits(page, 'its time');
        await page.getByRole('dialog').getByRole('button', { name: 'Fermer' }).tap();
        chat.factory.orders = [contested({ movedAt: Date.now() })];
        await expect(act(page).getByRole('button', { name: 'Aller à l’objection' })).toBeInViewport({ ratio: 1 });
        await fits(page, 'an objection');
      });

    for (const where of pages)
      test(`fits its pages and a finger: corrections on the page of ${where === 'agent' ? 'their agent' : 'their order'}`, { tag: '@flow' }, async ({ page }) => {
        const { foot } = await corrected(page, where);
        const back = foot.getByRole('button', { name: 'Renvoyer 2 corrections' });
        await expect(back).toBeInViewport({ ratio: 1 });
        await fits(page, 'the corrections that wait');
        await foot.getByRole('button', { name: 'Ajouter un mot à tes corrections' }).tap();
        await expect(foot.getByRole('textbox')).toBeInViewport({ ratio: 1 });
        await expect(back).toBeInViewport({ ratio: 1 });
        await fits(page, 'their word');
      });

    test('fits its pages and a finger: an image that waits to be sent', { tag: '@flow' }, async ({ page }) => {
      await talk(page);
      await page.locator('input[type=file]').setInputFiles({
        name: 'capture.png',
        mimeType: 'image/png',
        buffer: Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64'),
      });
      await expect(page.getByRole('button', { name: 'Retirer capture.png' })).toBeVisible();
      await fits(page, 'an image');
    });

    test('fits its pages and a finger: what waits for a fingerprint', { tag: '@flow' }, async ({ page }) => {
      const { list } = await requests(page);
      await fits(page, 'list');
      await list.locator('[data-reference]').first().tap();
      await expect(list.getByRole('radio', { name: /Refuser/ })).toBeVisible();
      await fits(page, 'proposal');
      await list.getByRole('radio', { name: /Refuser/ }).tap();
      await fits(page, 'refusal');
    });
  });

/** A sheet stands on the bottom edge: its ground goes under the bar of Android, not its last line, nor its buttons. */
const rests = (sheet: Locator) =>
  expect
    .poll(() =>
      sheet.evaluate((el) => {
        const body = el.querySelector('[data-part=dialog-body]');
        body?.scrollTo(0, body.scrollHeight);
        const { top, bottom } = el.getBoundingClientRect();
        const ends = [...el.querySelectorAll(':not(:has(*))')].filter((one) => one.checkVisibility()).map((one) => one.getBoundingClientRect().bottom);
        return [top >= 32, bottom === innerHeight, Math.max(...ends) <= innerHeight - 24];
      }),
    )
    .toEqual([true, true, true]);

test('nothing stands under the bars of Android', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await bars(page);
  const between = (part: Locator) =>
    expect
      .poll(() => part.evaluate((el) => [el.getBoundingClientRect().top >= 32, el.getBoundingClientRect().bottom <= innerHeight - 24]))
      .toEqual([true, true]);
  await day(page, afternoon());
  await between(here(page));
  await between(page.locator('[data-part=composer] .composer-box'));
  await rests(await menu(page));
  await page.keyboard.press('Escape');
  await tool(page, 'Oublier cet ordinateur');
  await rests(page.getByRole('alertdialog'));
  await page.keyboard.press('Escape');
  // This one has no foot.
  await page.keyboard.press('?');
  await rests(page.getByRole('dialog', { name: 'Raccourcis' }));
  await page.keyboard.press('Escape');
  await between((await machine(page, 'atelier')).getByRole('heading', { level: 1 }));
  await visit(page, 'Aujourd’hui');
  await every(page);
  await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
  await between(beside(page).getByRole('button', { name: 'Détails' }));
  await between(beside(page).locator('.composer-box'));
});

test('a long dialog and its question stay between the bars of Android', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await bars(page);
  const { list } = await requests(page);
  await list.locator('[data-reference]').first().tap();
  await list.getByRole('radio', { name: /Refuser/ }).tap();
  await list.getByRole('combobox').selectOption('unneeded');
  await list.getByRole('button', { name: 'Refuser…' }).tap();
  await expect(page.getByRole('alertdialog')).toBeVisible();
  /** The first one is hidden to a screen reader from there on. */
  for (const layer of await page.locator('[role=dialog], [role=alertdialog]').all()) await rests(layer);
});

/** Where it stands in the window, to the pixel. */
const topOf = (part: Locator) => part.evaluate((el) => Math.round(el.getBoundingClientRect().top));

/** Where it stands once the page has moved it for the last time: it takes a few frames to make room for a keyboard. */
const restOf = (part: Locator) =>
  part.evaluate(async (el) => {
    const top = () => Math.round(el.getBoundingClientRect().top);
    for (let [place, frames] = [top(), 0]; ; frames++) {
      if (frames === 8) return place;
      await new Promise(requestAnimationFrame);
      if (top() !== place) [place, frames] = [top(), 0];
    }
  });

/** With the size that its phone gives to a text. */
async function result(page: Page, text = 1) {
  await open(page, undefined, true, true);
  if (text > 1) await enlarge(page, text);
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).tap();
  const entry = page.getByRole('button', { name: 'Voir le résultat' });
  const sheet = page.locator('[data-part=sheet]');
  await expect(sheet).toBeVisible();
  if (!(await entry.isVisible())) await sheet.locator('.order-foot button').first().tap();
  await entry.tap();
  return page.getByRole('dialog', { name: 'Résultat de la PR' });
}

/** A phone, then what the keyboard leaves of it. */
type Phone = [held: ViewportSize, left: ViewportSize];
const upright: Phone = [small.viewport, { width: 360, height: 456 }];
const sideways: Phone = [{ width: 780, height: 360 }, { width: 780, height: 160 }];

/** Android shortens the page by the height of its keyboard, which stands over the bar of gestures too. */
async function type(page: Page, [, left]: Phone) {
  await bars(page, { top: 32, bottom: 0 });
  await page.setViewportSize(left);
  // The field can be visible before the workspace has laid out the shorter page.
  await afterWorkspaceResize(page);
}

async function line(page: Page, text = 1, adjust?: Adjust) {
  await factory(page, adjust);
  if (text > 1) await enlarge(page, text);
  await visit(page, 'Usine');
  const project = await toProject(page);
  await project.getByRole('button', { name: 'Changer · Code' }).tap();
  return project;
}

/** Where the owner writes, and what sends it. */
const fields: Record<string, (page: Page, text?: number, adjust?: Adjust, prepare?: Prepare) => Promise<[field: Locator, send: Locator]>> = {
  async 'a message to Fleet'(page, _, adjust, prepare) {
    await talk(page, prepare, adjust);
    const foot = page.locator('[data-part=composer]');
    return [foot.getByRole('textbox'), foot.locator('[type=submit]')];
  },
  async 'a message to an agent'(page) {
    await day(page, afternoon());
    await every(page);
    await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
    return [beside(page).getByRole('textbox'), beside(page).getByRole('button', { name: 'Envoyer' })];
  },
  async 'a message to the agent of an order'(page) {
    await read(page, checking());
    return [agent(page).getByRole('textbox'), agent(page).getByRole('button', { name: 'Envoyer' })];
  },
  /** Its act has the foot until its owner writes. */
  async 'a message to the agent of an order to merge'(page) {
    await read(page, ready());
    await act(page).getByRole('button', { name: /^Écrire à son agent/ }).tap();
    return [agent(page).getByRole('textbox'), agent(page).getByRole('button', { name: 'Envoyer' })];
  },
  /** The corrections leave it the foot once it is asked for. */
  async 'a word with corrections'(page) {
    const { foot } = await corrected(page);
    await foot.getByRole('button', { name: 'Ajouter un mot à tes corrections' }).tap();
    return [foot.getByRole('textbox'), foot.getByRole('button', { name: /^Renvoyer 2 corrections/ })];
  },
  /** What it is about stands over its words. */
  async 'a message about a decision'(page) {
    await day(page, night());
    const ex = page.locator('[data-part=open-exchange]');
    if (await ex.isVisible()) await ex.tap();
    await page.getByRole('button', { name: /^\S+ questions$/ }).filter({ visible: true }).tap();
    const decided = page.getByRole('complementary', { name: 'Tranché pour toi' }).getByRole('listitem');
    await decided.filter({ hasText: 'Je garde les filtres' }).getByRole('button', { name: 'Revenir dessus' }).tap();
    return [beside(page).getByRole('textbox'), beside(page).getByRole('button', { name: 'Envoyer' })];
  },
  async 'a free answer'(page, _, adjust) {
    await open(page, adjust, true, true);
    const card = page.locator('[data-part=ask-decision]');
    await card.locator('[data-option-other]').tap();
    return [card.getByRole('textbox'), card.getByRole('button', { name: 'Continuer' })];
  },
  /** Three buttons under one answer. */
  async 'an answer to correct'(page, text = 1) {
    await open(page, undefined, true, true);
    if (text > 1) await enlarge(page, text);
    await draftChoices(page);
    const card = page.locator('[data-part=ask-decision]');
    await card.getByRole('checkbox', { name: 'Contacts' }).check();
    await awake(page);
    await card.getByRole('button', { name: 'Relire', exact: true }).tap();
    await awake(page);
    await card.getByRole('button', { name: 'Modifier la réponse 2' }).tap();
    await expect(card.locator('[data-part=request-stands]')).toHaveText('Question 2 sur 3, envoyées ensemble');
    await awake(page);
    return [card.getByRole('textbox'), card.getByRole('button', { name: 'Continuer' })];
  },
  async 'a free answer from the day'(page, _, adjust) {
    await open(page, adjust, true, true);
    await today(page).tap();
    const card = page.locator('[data-part=day] [data-part=ask-decision]');
    await card.locator('[data-option-other]').tap();
    return [card.getByRole('textbox'), card.getByRole('button', { name: 'Continuer' })];
  },
  async 'an answer to correct from the day'(page, text = 1) {
    await open(page, undefined, true, true);
    if (text > 1) await enlarge(page, text);
    await draftChoices(page);
    await today(page).tap();
    const card = page.locator('[data-part=day] [data-part=ask-decision]');
    await card.getByRole('checkbox', { name: 'Contacts' }).check();
    await awake(page);
    await card.getByRole('button', { name: 'Relire', exact: true }).tap();
    await awake(page);
    await card.getByRole('button', { name: 'Modifier la réponse 2' }).tap();
    await expect(card.locator('[data-part=request-stands]')).toHaveText('Question 2 sur 3, envoyées ensemble');
    await awake(page);
    return [card.getByRole('textbox'), card.getByRole('button', { name: 'Continuer' })];
  },
  async 'a message from the day'(page, _, adjust, prepare) {
    await talk(page, prepare, adjust);
    await today(page).tap();
    const foot = page.locator('#main-pane [data-part=composer]');
    return [foot.getByRole('textbox'), foot.locator('[type=submit]')];
  },
  async 'the reason of a refusal'(page) {
    const { list } = await requests(page);
    await list.locator('[data-reference]').first().tap();
    await list.getByRole('radio', { name: /Refuser/ }).tap();
    await list.getByRole('combobox').selectOption('unneeded');
    return [list.getByRole('textbox'), list.getByRole('button', { name: 'Refuser…' })];
  },
  async 'a new order'(page, _, adjust) {
    await factory(page, adjust);
    await visit(page, 'Usine');
    await writes(page).tap();
    const form = page.getByRole('form', { name: 'Nouveau travail' });
    return [form.getByLabel('Demande'), form.getByRole('button', { name: /^Lancer/ })];
  },
  /** What is said of the other one takes a line of its own, over the button. */
  async 'a work close to another'(page, _, adjust) {
    await factory(page, adjust);
    await visit(page, 'Usine');
    await writes(page).tap();
    const form = page.getByRole('form', { name: 'Nouveau travail' });
    await form.getByLabel('Demande').fill('Exporter les factures en PDF. ');
    await expect(form).toContainText('Un travail proche avance déjà');
    return [form.getByLabel('Demande'), form.getByRole('button', { name: /^Lancer/ })];
  },
  /** What it says of that stands with its button. */
  async 'a new order that did not leave'(page) {
    const { holdRequest } = await factory(page);
    await visit(page, 'Usine');
    await writes(page).tap();
    const form = page.getByRole('form', { name: 'Nouveau travail' });
    await form.getByLabel('Demande').fill('Réparer la redirection');
    const held = holdRequest('order');
    await form.getByRole('button', { name: /^Lancer/ }).tap();
    await expect.poll(held.waiting).toBe(true);
    held.release('timeout');
    await expect(form.getByRole('alert')).toBeVisible();
    return [form.getByLabel('Demande'), form.getByRole('button', { name: /^Lancer/ })];
  },
  async 'an answer completed'(page) {
    await open(page, undefined, true, true);
    const card = page.locator('[data-part=ask-decision]');
    await card.getByRole('radio').first().tap();
    await card.getByRole('button', { name: 'Ajouter une précision' }).tap();
    return [card.getByRole('textbox'), card.getByRole('button', { name: 'Continuer' })];
  },
  /** « Retour » stands beside its button. */
  async 'the answer to a second question'(page) {
    await open(page, undefined, true, true);
    const card = page.locator('[data-part=ask-decision]');
    await card.getByRole('radio').first().tap();
    await awake(page);
    await card.getByRole('button', { name: 'Continuer' }).tap();
    await expect(card.getByRole('button', { name: 'Retour' })).toBeVisible();
    return [card.getByRole('textbox'), card.getByRole('button', { name: 'Continuer' })];
  },
  async 'the instructions of a line'(page, text, adjust) {
    const editor = await line(page, text, adjust);
    return [editor.getByLabel('Consignes pour l’agent'), editor.getByRole('button', { name: /^Revoir / })];
  },
  async 'the request of a step'(page) {
    const editor = await line(page);
    await editor.getByRole('button', { name: 'Ajouter une étape' }).tap();
    return [editor.getByLabel('Ce que demande l’étape 1'), editor.getByRole('button', { name: /^Revoir / })];
  },
  async 'a correction'(page, text) {
    const dialog = await result(page, text);
    await dialog.getByText('Demander une correction').tap();
    return [dialog.getByLabel('Ce qui doit changer'), dialog.getByRole('button', { name: 'Envoyer à l’agent' })];
  },
  async 'a check'(page, text) {
    const dialog = await result(page, text);
    await dialog.getByRole('button', { name: 'Ajouter une vérification' }).tap();
    return [dialog.getByLabel('Scénario'), dialog.getByRole('button', { name: 'Enregistrer mon observation' })];
  },
  async 'the request of a review'(page) {
    const dialog = await result(page);
    await dialog.getByText('Demander une review').tap();
    const field = dialog.getByLabel('Message de review');
    /** Without the words of the PR: one more could start a line, with the letters of another machine. */
    await field.fill('');
    return [field, dialog.getByRole('button', { name: 'Relire la demande' })];
  },
  async 'the time of a message in Slack'(page) {
    const { panel, peer, send } = await invitation(page);
    peer.sending.unknown = true;
    await send.tap();
    await confirm(page, 'Envoyer la demande');
    return [panel.getByLabel(/^Horodatage Slack/), panel.getByRole('button', { name: 'Vérifier dans Slack' })];
  },
  /** It acts as one types. */
  async 'the filter of the reviews'(page, _, adjust) {
    await open(page, (board) => {
      adjust?.(board);
      board.prs!.requests = Array.from({ length: 9 }, (_, i) => ({ repo: 'atelier/app', number: 100 + i, title: 'Avis ' + i }));
    }, true, true);
    await visit(page, 'Reviews');
    const filter = page.getByRole('searchbox', { name: 'Filtrer les reviews' });
    return [filter, filter];
  },
};

/** Both whole over the keyboard: at the first touch, after a word, which moves nothing, then once the text is longer than its box. */
const shows = (what: string, phone: Phone, text = 1) => async ({ page }: { page: Page }) => {
  await page.setViewportSize(phone[0]);
  await pocket(page);
  await bars(page);
  const [field, send] = await fields[what](page, text);
  /** What scrolls to the field can bring the line of its question under the finger. */
  await expect(async () => {
    await field.tap();
    await expect(field).toBeFocused({ timeout: 1000 });
  }).toPass();
  await type(page, phone);
  await expect.poll(() => clear(field)).toBe(true);
  /** A line that has not changed has nothing to send. */
  if (!/ of a (line|step)$/.test(what)) await expect.poll(() => clear(send)).toBe(true);
  const before = await restOf(field);
  await page.keyboard.insertText('Un mot');
  await expect.poll(() => clear(send)).toBe(true);
  expect(await topOf(field)).toBe(before);
  await page.keyboard.insertText('. Une phrase assez longue pour prendre plusieurs lignes.'.repeat(14));
  await expect.poll(() => clear(field)).toBe(true);
  await expect.poll(() => clear(send)).toBe(true);
  if (await field.evaluate((el) => el.matches('textarea'))) expect((await lines(field)) % 1, 'it ends on a whole line').toBe(0);
};

const tilted: Phone = [{ width: 844, height: 390 }, { width: 844, height: 180 }];
/** Its act stands under it, or beside it. The first one is without its keyboard. */
for (const [what, rows, phone = tilted] of [
  ['a new order', 9, [large.viewport, large.viewport]],
  ['the request of a review', 9, [large.viewport, large.viewport]],
  ['a new order', 2, sideways],
  ['a new order', 3],
  ['a free answer', 3],
  ['a correction', 2],
  ['a message to Fleet', 1],
  ['a message to an agent', 1],
] as [string, number, Phone?][])
  test(`where a phone leaves ${phone[1].height} px, ${what} shows ${rows} of its lines at most, and the one that is written is black`, { tag: '@flow' }, async ({ page }) => {
    await shows(what, phone)({ page });
    const field = page.locator('textarea:focus');
    expect(await lines(field)).toBe(rows);
    await field.fill('Une ligne\n'.repeat(39) + 'Une ligne');
    for (let i = 0; i < 20; i++) await field.press('ArrowUp');
    const { lines: seen, thread } = await ink(page, field);
    const faded = seen.map((one) => one < 0.99);
    expect(thread, 'it says where one is, in a single line too').toBeGreaterThan(8);
    expect(thread).toBeLessThan(rows * 16);
    expect(faded).toEqual(Array.from({ length: rows }, (_, i) => rows > 2 && (i === 0 || i === rows - 1)));
  });

/** Its margins are smaller over the keyboard. */
test('a text of a dialog shows whole again once the keyboard of a phone held sideways has gone', { tag: '@flow' }, async ({ page }) => {
  await deaf(page);
  await page.setViewportSize(tilted[0]);
  await pocket(page);
  await bars(page);
  const [field] = await fields['the request of a review'](page);
  await field.tap();
  await type(page, tilted);
  await page.keyboard.insertText('Une ligne\nUne autre\nLa dernière');
  await expect.poll(() => lines(field)).toBe(2);
  await page.setViewportSize(tilted[0]);
  await expect.poll(() => lines(field)).toBe(3);
  await expect(field).not.toHaveAttribute('data-under');
});

const lower: Phone = [{ width: 360, height: 640 }, { width: 360, height: 300 }];
const larger: Phone = [{ width: 390, height: 844 }, { width: 390, height: 500 }];

/** It stands under its text, over the act that stays at the foot. */
for (const [held, phone] of Object.entries({ 'upright, a larger one,': larger, sideways }))
  for (const [what, most] of Object.entries({ 'a message to Fleet': 8192, 'a free answer': 4096, 'the reason of a refusal': 1000, 'a new order': 65536, 'a correction': 4096, 'a check': 180, 'the request of a review': 1200 }))
    test(`over the keyboard of a phone held ${held} ${what} says how much is too long, and shows it whole`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(phone[0]);
      await pocket(page);
      await bars(page);
      const [field] = await fields[what](page);
      await field.tap();
      await type(page, phone);
      const calm = Math.floor(0.94 * most) - 1;
      await field.fill('a'.repeat(calm));
      const says = page.getByText(/^Encore \d|de trop/).filter({ visible: true });
      await expect(says).toHaveCount(0);
      /** It comes with a letter that starts no line. */
      await page.keyboard.insertText('aa');
      await expect.poll(() => clear(says)).toBe(true);
      await page.keyboard.insertText('a'.repeat(most - calm - 1));
      await expect(says).toHaveText(/^1 caractère de trop, .+ au plus$/);
      await expect.poll(() => clear(says)).toBe(true);
      expect(await topOf(says)).toBeGreaterThanOrEqual(await field.evaluate((el) => Math.floor(el.getBoundingClientRect().bottom)));
      expect(await clear(field)).toBe(true);
    });

for (const [held, phone] of Object.entries({ upright, 'upright, a lower one,': lower, 'upright, a larger one,': larger, sideways }))
  for (const what of Object.keys(fields))
    test(`the keyboard of a phone held ${held} covers neither ${what} nor its button`, { tag: '@flow' }, shows(what, phone));

/** It has no button of its own: what sends it leaves with the keyboard there, and leaves its room to the line. */
for (const [held, phone] of Object.entries({ upright, 'upright, a lower one,': lower, 'upright, a larger one,': larger, sideways }))
  for (const where of pages)
    test(`the keyboard of a phone held ${held} covers neither a correction nor its line, on the page of its ${where}`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(phone[0]);
      await pocket(page);
      await bars(page);
      const { line, card, foot } = await corrected(page, where, 1);
      const back = foot.getByRole('button', { name: /^Renvoyer/ });
      await expect(back).toBeInViewport({ ratio: 1 });
      await line(10).tap();
      await type(page, phone);
      await expect(foot).toBeHidden();
      const both = async () => {
        await expect(card(2)).toBeInViewport({ ratio: 1 });
        /** All lines stretch to the longest one. Their number spans their height and stays in the column. */
        await expect(line(10).locator('[data-part=number]')).toBeInViewport({ ratio: 1 });
        await expect.poll(() => clear(line(10).locator('[data-part=number]'))).toBe(true);
        await expect.poll(() => clear(card(2))).toBe(true);
      };
      await both();
      const before = await restOf(card(2));
      await page.keyboard.insertText('Un mot');
      await expect(card(2).getByRole('textbox')).toHaveValue('Un mot');
      expect(await restOf(card(2)), 'a letter moves nothing').toBe(before);
      await page.keyboard.insertText('. Une phrase assez longue pour prendre plusieurs lignes.'.repeat(12));
      await both();
      await bars(page);
      await page.setViewportSize(phone[0]);
      await expect(back).toHaveText('Renvoyer 2 corrections');
      await expect(back).toBeInViewport({ ratio: 1 });
    });

test('A phone held sideways has room for the line and its correction after Escape', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  await pocket(page);
  await bars(page);
  const { line, card } = await corrected(page);
  await expect(line(10)).toBeFocused();
  await expect.poll(() => clear(line(10).locator('[data-part=number]'))).toBe(true);
  await expect.poll(() => clear(card(2))).toBe(true);
});

for (const where of pages)
  test(`under a finger one row leads to each correction of the ${where}, and their word comes once it is asked for`, { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await bars(page);
    const { line, card, foot } = await corrected(page, where);
    const back = foot.getByRole('button', { name: 'Renvoyer 2 corrections' });
    const add = foot.getByRole('button', { name: 'Ajouter un mot à tes corrections' });
    const word = foot.getByRole('textbox');
    const figures = foot.getByRole('group', { name: 'Corrections à renvoyer' });
    await expect(figures).toContainText('Touche-les pour les relire');
    await expect(word).toBeHidden();
    /** One reads it again: no keyboard opens. */
    await figures.getByRole('button', { name: /^Voir la correction 1 :/ }).tap();
    await expect(line(9)).toBeFocused();
    /** All lines stretch to the longest one. Their number spans their height and stays in the column. */
    await expect(line(9).locator('[data-part=number]')).toBeInViewport({ ratio: 1 });
    await expect.poll(() => clear(line(9).locator('[data-part=number]'))).toBe(true);
    await expect(card(1)).toBeInViewport({ ratio: 1 });
    const high = await topOf(back);
    await add.tap();
    await expect(word).toBeFocused();
    await expect(add).toHaveCount(0);
    expect(await topOf(back), 'the act stays where it was').toBe(high);
    await type(page, upright);
    await expect(figures).toBeHidden();
    await expect(back).toBeInViewport({ ratio: 1 });
    await bars(page);
    await page.setViewportSize(upright[0]);
    await expect(figures).toBeVisible();
    await card(1).getByRole('textbox').tap();
    await expect(word, 'it stays until they have left').toBeVisible();
    await back.tap();
    await expect(figures).toHaveCount(0);
    if (where === 'order') await expect(foot.getByRole('link', { name: 'Fusionner #241' })).toBeVisible();
    else await expect(word).toBeVisible();
  });

/** A larger text takes more lines above and under what scrolls in a dialog, and makes a higher button. */
for (const [what, phone, text] of [
  ...['a correction', 'a check'].flatMap((what) => [[what, upright, 115], [what, larger, 115], [what, larger, 130]] as const),
  ['the instructions of a line', sideways, 115],
  ['an answer to correct', sideways, 130],
  ['an answer to correct from the day', sideways, 130],
] as const)
  test(`with a text of ${text} %, the keyboard of a phone ${phone[0].width} px wide covers neither ${what} nor its button`, { tag: '@flow' }, shows(what, phone, text / 100));

/** With this room the bars of a dialog stay in place, and only what is between them scrolls. */
test('the keyboard of a large phone covers neither the request of a review nor its button', { tag: '@flow' }, shows('the request of a review', [large.viewport, { width: 412, height: 580 }]));

/** How high the box of a message is, where its act stands from its right end and its foot, and what shows of it. */
const shape = (box: Locator) =>
  box.evaluate((el) => {
    const act = el.lastElementChild!.lastElementChild!;
    const [all, one] = [el, act].map((part) => part.getBoundingClientRect());
    const { backgroundClip, borderLeftColor } = getComputedStyle(act);
    return {
      high: Math.round(all.height),
      act: [all.right - one.right, all.bottom - one.bottom, one.width, one.height].map(Math.round),
      shows: [backgroundClip, borderLeftColor, act.clientWidth, act.clientHeight],
    };
  });
/** The one of the drawing: its words, then a row as high as a finger, whose act shows 4 px less on each side. */
const drawn = { high: 83, act: [5, 3, 44, 44], shows: ['padding-box', 'rgba(0, 0, 0, 0)', 36, 36] };

for (const what of ['a message to Fleet', 'a message to an agent'])
  test(`under a finger ${what} has one shape, empty, touched and written in, and names no key`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(larger[0]);
    await pocket(page);
    await bars(page);
    const [field, send] = await fields[what](page);
    const box = field.locator('xpath=..');
    expect(await shape(box)).toEqual(drawn);
    await field.tap();
    await type(page, larger);
    await expect.poll(() => shape(box)).toEqual(drawn);
    await page.keyboard.insertText('i'.repeat(60));
    await expect(send).toBeEnabled();
    expect(await shape(box)).toEqual(drawn);
    await expect(box.locator('.lucide-corner-down-left').filter({ visible: true })).toHaveCount(0);
  });

test('under a finger the act of a message keeps its shape while an answer that is ready goes before it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(larger[0]);
  await pocket(page);
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  await box.getByRole('textbox').fill('Un mot');
  expect(await filled(page)).toEqual(['Envoyer']);
  await page.locator('[data-part=ask-decision]').getByRole('radio').first().check();
  await expect.poll(() => filled(page)).not.toContain('Envoyer');
  expect(await shape(box)).toEqual(drawn);
});

test('under a finger the box of an agent has one shape', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1366, height: 1024 });
  await pocket(page);
  await day(page, afternoon());
  await every(page);
  await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
  const box = beside(page).locator('.composer-box');
  await expect(box.getByRole('textbox')).toHaveCount(1);
  expect(await shape(box)).toEqual(drawn);
  await box.tap();
  await expect(box.getByRole('textbox')).toBeFocused();
  expect(await shape(box)).toEqual(drawn);
});

/** On one row with its button, or not, a message keeps over it what it is about. */
for (const phone of [lower, tilted, larger])
  test(`over the keyboard of a phone, ${phone[1].width} by ${phone[1].height} px, what a message is about stays in its box, with its cross`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(phone[0]);
    await pocket(page);
    await bars(page);
    const [field] = await fields['a message about a decision'](page);
    await field.tap();
    await type(page, phone);
    const about = beside(page).locator('.composer-box [data-part=about]');
    await expect.poll(() => clear(about.getByRole('button'))).toBe(true);
    expect(await about.evaluate((el: HTMLElement) => el.parentElement!.clientWidth - el.offsetWidth), 'from one edge to the other').toBe(0);
  });

/** Whether a message has room for some words, on one row with its button, and that one its place at the right of the box. */
const row = (field: Locator) =>
  field.evaluate((el) => {
    const box = el.closest('form')!.getBoundingClientRect();
    const [text, send] = [el, el.closest('form')!.querySelector('[type=submit]')!].map((part) => part.getBoundingClientRect());
    return { words: text.width >= 144, one: text.top <= send.top && text.bottom >= send.bottom, right: Math.abs(box.right - 5 - send.right) < 1 };
  });
const picker = (page: Page) => page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });

for (const width of [320, 360, 390])
  for (const what of ['a message to Fleet', 'a message from the day'])
    test(`${what} keeps room for its words on one row, over the keyboard of a small phone, ${width} px wide`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: 640 });
      await pocket(page);
      await bars(page);
      const [field] = await fields[what](page);
      await field.tap();
      await type(page, [{ width, height: 640 }, { width, height: 300 }]);
      await expect.poll(() => row(field)).toEqual({ words: true, one: true, right: true });
      /** Who reads it is the usual one: it is still read, and a key brings it back. */
      await expect.poll(() => clear(picker(page))).toBe(false);
      await picker(page).focus();
      await expect.poll(() => clear(picker(page))).toBe(true);
      await expect.poll(async () => (await row(field)).words).toBe(true);
      /** It is there too once nobody writes. */
      await picker(page).blur();
      await expect.poll(() => picker(page).scrollIntoViewIfNeeded().then(() => clear(picker(page)))).toBe(true);
    });

/** A reply under way has its button there too. */
for (const [what, phone, other] of [
  ['a message to Fleet', [{ width: 320, height: 568 }, { width: 320, height: 280 }], false],
  ['a message to Fleet', [{ width: 320, height: 568 }, { width: 320, height: 280 }], true],
  ['a message from the day', [{ width: 640, height: 360 }, { width: 640, height: 160 }], true],
] as [string, Phone, boolean][])
  test(`${what} keeps its button at the right of its box, ${phone[0].width} px wide${other ? ', and the name of another model in sight' : ''}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(phone[0]);
    await pocket(page);
    await bars(page);
    const [field, send] = await fields[what](page, 1, ({ desktop }) => void (desktop.chiefStop = true), ({ state, turns }) => {
      if (other) state.profiles!.push(syntheticProfileOption({ id: 'sol', provider: 'codex', model: 'un-modele-au-nom-tres-long', effort: 'xhigh', available: true }));
      Object.assign(turns.at(-1)!, { state: 'pending', reply: null, finished: null });
    });
    if (other) {
      await picker(page).tap();
      await page.getByRole('option').last().tap();
    }
    await field.tap();
    await type(page, phone);
    await expect.poll(() => row(field)).toMatchObject({ words: true, right: true });
    await expect.poll(() => clear(send)).toBe(true);
    await expect.poll(() => clear(picker(page))).toBe(other);
    if (other) await expect.poll(() => picker(page).getByText('un-modele').evaluate((el) => el.clientWidth)).toBeGreaterThan(24);
  });

/** A device that keeps nothing more says so beside what it has refused, and a source that is late is said under the bar. */
for (const [what, held, phone, stale] of [
  ['the instructions of a line', 'upright', upright, false],
  ['the instructions of a line', 'sideways', sideways, true],
  ['a new order', 'sideways', sideways, true],
  ['a free answer', 'sideways', sideways, true],
  ['a free answer from the day', 'sideways', sideways, true],
  ['the filter of the reviews', 'sideways', sideways, true],
] as const)
  test(`on a device that is full${stale ? ', with a source that is late' : ''}, the keyboard of a phone held ${held} covers neither ${what} nor its button`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(phone[0]);
    await pocket(page);
    await bars(page);
    const [field, send] = await fields[what](page, 1, ({ sources }) => void (sources[0].stale = stale));
    const late = page.locator('[data-part=late] > *');
    await expect(late).toHaveCount(stale ? 1 : 0);
    await page.evaluate(() => {
      Storage.prototype.setItem = () => {
        throw new DOMException('full', 'QuotaExceededError');
      };
    });
    await field.tap();
    await type(page, phone);
    await page.keyboard.insertText('Un mot. Une phrase assez longue pour prendre plusieurs lignes.'.repeat(14));
    if (field !== send) await expect(page.getByText(/^(Le brouillon reste seulement dans cette fenêtre|Brouillon en mémoire uniquement)/)).toBeAttached();
    await expect.poll(() => clear(field)).toBe(true);
    await expect.poll(() => clear(send)).toBe(true);
    if (!stale) return;
    /** It is still read, and drawn again once the keyboard has left. */
    await expect(page.locator('[data-part=late]')).toMatchAriaSnapshot('- status: /GitHub/');
    await page.setViewportSize(phone[0]);
    await expect.poll(() => clear(late)).toBe(true);
  });

test('what comes over a form, and what leaves, moves neither the field nor what is written there', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(upright[0]);
  await pocket(page);
  await bars(page);
  const { state } = await factory(page);
  await visit(page, 'Usine');
  await writes(page).tap();
  const field = page.getByRole('form', { name: 'Nouveau travail' }).getByLabel('Résultat attendu');
  await field.tap();
  await type(page, upright);
  await page.keyboard.insertText('Un mot');
  await expect.poll(() => clear(field)).toBe(true);
  const before = await restOf(field);
  for (const [what, strip] of [
    ['late', page.locator('[data-part=late] > *')],
    ['offline', page.locator('[data-part=stopped]')],
  ] as const)
    for (const is of [true, false]) {
      state[what] = is;
      await poll(page);
      await expect(strip.first()).toBeVisible({ visible: is });
      await expect.poll(() => topOf(field), what).toBe(before);
      expect(await clear(field), what).toBe(true);
    }
});

/** By the wheel, as by a finger: a press of the test would bring into view what no hand can. */
test('sideways, a form that opens in a dialog scrolls to its end before the keyboard does', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(sideways[0]);
  await pocket(page);
  await bars(page);
  const dialog = await result(page);
  await dialog.getByRole('button', { name: 'Ajouter une vérification' }).tap();
  const end = dialog.getByRole('checkbox', { name: /^Joindre deux captures/ });
  await expect(end).toBeAttached();
  await page.mouse.move(sideways[0].width / 2, sideways[0].height / 2);
  await expect
    .poll(async () => {
      await page.mouse.wheel(0, 300);
      return clear(end);
    })
    .toBe(true);
});

for (const [who, reach] of Object.entries({
  async Fleet(page: Page) {
    const rig = await open(page, undefined, true, true);
    const ex = page.locator('[data-part=open-exchange]');
    if (await ex.isVisible()) await ex.tap();
    return [rig, page.locator('[data-part=composer]')] as const;
  },
  async 'an agent'(page: Page) {
    const rig = await day(page, afternoon());
    await every(page);
    await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
    return [rig, beside(page).locator('.foot')] as const;
  },
}))
  test(`sideways, what stops a message to ${who} is said over it and moves nothing`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(sideways[0]);
    await pocket(page);
    await bars(page);
    const [rig, foot] = await reach(page);
    const field = foot.getByRole('textbox');
    await field.tap();
    await type(page, sideways);
    await page.keyboard.insertText('Un mot');
    await expect.poll(() => clear(field)).toBe(true);
    const before = await restOf(field);
    rig.state.offline = true;
    await poll(page);
    const stop = who === 'Fleet' ? page.locator('[data-part=stopped]:visible p') : foot.locator('[data-part=stopped] p');
    await expect(stop).toContainText(/connexion/);
    await expect.poll(() => clear(stop)).toBe(true);
    expect(await topOf(field)).toBe(before);
  });

const field = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
test('a large message stays open when its menu rises over it', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true);
  await field(page).fill('Un\nDeux\nTrois');
  await page.getByRole('button', { name: 'Agrandir le champ' }).tap();
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.getByRole('button', { name: /^Joindre un fichier,/ }).tap();
  await expect(page.getByRole('menu')).toBeInViewport();
  await expect(page.locator('.composer-box[data-larger]')).toBeVisible();
});

test('the grip of a large message over the day keeps the keyboard until a second pull down', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true);
  await today(page).tap();
  const text = field(page);
  const words = 'La ligne\n'.repeat(40) + 'La fin';
  await text.fill(words);
  const grip = page.locator('[data-part=grip]').filter({ visible: true });
  const button = page.getByRole('button', { name: 'Agrandir le champ' });
  await expect.poll(() => button.evaluate((el: HTMLButtonElement) => [el.offsetWidth, el.offsetHeight])).toEqual([44, 44]);
  const hand = await finger(page);
  const pull = async (by: number, cancelled = false) => {
    await expect(grip).toBeInViewport();
    const { x, y, width, height } = (await grip.boundingBox())!;
    await hand.down({ x: x + width / 2, y: y + height / 2 });
    await hand.by(by, 4);
    await (cancelled ? hand.lost() : hand.up());
  };
  const day = page.locator('#day-pane');
  const height = await day.evaluate((el) => el.clientHeight);
  await pull(-60, true);
  await expect(button).toBeVisible();
  await pull(-60);
  await expect.poll(() => lines(text)).toBeGreaterThan(15);
  await expect.poll(() => day.evaluate((el) => el.clientHeight)).toBe(height);
  await expect(text).toBeFocused();
  await page.setViewportSize({ width: 360, height: 500 });
  await expect.poll(() => lines(text)).toBeGreaterThan(8);
  await expect.poll(() => text.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThan(2);
  await pull(60);
  await expect(button).toBeVisible();
  await expect(text).toBeFocused();
  await pull(60);
  await expect(text).not.toBeFocused();
  await page.setViewportSize(small.viewport);
  await pull(-60);
  await expect(text).not.toBeFocused();
  await goBack(page);
  await expect(button).toBeVisible();
  await pull(-60);
  await expect(button).toBeHidden();
  await page.setViewportSize({ width: 844, height: 390 });
  await expect(grip).toBeHidden();
  await expect(page.locator('[data-larger]')).toHaveCount(0);
  await expect(button).toBeHidden();
  await expect(text).toHaveValue(words);
});

test('sideways, a message that waits its turn is read over the keyboard, not drawn', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(sideways[0]);
  await pocket(page);
  await bars(page);
  await open(page, ({ needsYou }) => { needsYou.questions = { items: [], more: 0 }; }, true, true, {
    prepare(chat) {
      seedMessages(chat, 3);
      Object.assign(chat.turns[2], { state: 'pending', reply: null, finished: null });
    },
  });
  await field(page).fill('Puis le changelog');
  await field(page).press('Control+Enter');
  const line = page.getByRole('region', { name: 'Messages en file' }).getByRole('status');
  await field(page).tap();
  await expect.poll(() => clear(line)).toBe(true);
  await type(page, sideways);
  await expect.poll(() => clear(line)).toBe(false);
  await expect(line).toHaveText('Un message partira ensuite.');
  await page.setViewportSize(sideways[0]);
  await expect.poll(() => clear(line)).toBe(true);
});

for (const [what, acts] of Object.entries({
  'a free answer': (page: Page) => [
    today(page),
  ],
  'a message to an agent': (page: Page) => [beside(page).getByRole('button', { name: 'Retour' })],
}))
  test(`sideways, what leaves its room to ${what} is still read, and a key brings it back`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(sideways[0]);
    await pocket(page);
    await bars(page);
    const [field] = await fields[what](page);
    await field.tap();
    await type(page, sideways);
    for (const act of acts(page)) {
      await field.focus();
      await expect(act).toHaveCount(1);
      await expect.poll(() => clear(act)).toBe(false);
      await act.focus();
      await expect.poll(() => clear(act)).toBe(true);
    }
  });

test('under the day, the message leaves its room to an answer, is still read, and a key brings it back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(lower[0]);
  await pocket(page);
  await bars(page);
  const [field] = await fields['a free answer from the day'](page);
  const message = page.getByRole('textbox', { name: 'Message au Chief' });
  await expect.poll(() => clear(message)).toBe(true);
  await field.tap();
  await type(page, lower);
  await expect.poll(() => clear(message)).toBe(false);
  await expect(message).toHaveCount(1);
  const through = await message.evaluate((el) => {
    const { left, right, top, bottom } = el.getBoundingClientRect();
    return document.elementsFromPoint((left + right) / 2, (top + bottom) / 2).includes(el);
  });
  expect(through, 'nor is it drawn under the answer').toBe(false);
  /** What stays over the keyboard stands on its card. */
  const ground = await page.locator('[data-part=lead]').evaluate((el) => getComputedStyle(el).backgroundColor);
  await expect(page.locator('[data-part=lead] .acts')).toHaveCSS('background-color', ground);
  await message.focus();
  await expect.poll(() => clear(message)).toBe(true);
});

/** A work begins to wait while its owner reads another page: `goes` takes them there first. */
async function called(page: Page, goes?: (page: Page) => Promise<unknown>, other: Partial<FullOrder> = {}) {
  const at = Date.parse('2026-12-16T07:45:00Z');
  const orders = [
    order('dark', 'building', at, { ...other, title: 'Thème sombre', project: 'portail', threadId: worker.id }),
    order('csv', 'reviewing', at, { title: 'Exporter les factures en CSV', project: 'portail', who: 'fleet', action: 'review.logic: round 1 runs' }),
  ];
  const rig = await day(page, {
    subjects: [{ ...search }, worker],
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders }),
  });
  await goes?.(page);
  /** What the first reading finds calls for nothing: the window has it once it asks for what comes after. */
  await expect.poll(() => rig.chat.factory.calls.some((q) => 'after' in q)).toBe(true);
  rig.chat.factory.orders = orders.map((one) => (one.id === 'csv' ? { ...one, phase: 'ready', who: 'owner', action: 'merge https://github.com/atelier/portail/pull/97 on GitHub' } : one));
  await poll(page);
  await expect(call(page)).toHaveCount(1);
  return rig;
}
/** Until its page shows one still reads the day, where nothing calls. */
const toMachine = async (page: Page) => (await machine(page, 'atelier')).waitFor();
const toAgent = async (page: Page) => {
  await every(page);
  await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
  await expect(beside(page).locator('[data-part=head] h2')).toBeVisible();
};
const toSheet = async (page: Page) => {
  await visit(page, 'Usine');
  await lineOf(page, 'dark').tap();
  await sheet(page).waitFor();
};
const toExchange = async (page: Page) => {
  const ex = page.locator('[data-part=open-exchange]');
  if (await ex.isVisible()) await ex.tap();
};
/** Where the card stands on each page, upright and sideways: there a foot scrolls away with its page, unless it has a column of its own. */
const places: [string, string, string, ((page: Page) => Promise<unknown>)?][] = [
  ['Fleet', 'main .foot', 'main .foot', toExchange],
  ['an agent', '[data-part=subject] .foot', '.call-row', toAgent],
  ['Usine', '.call-row', '.call-row', (page) => visit(page, 'Usine')],
  ['a machine', 'main .foot', 'main .foot', toMachine],
  ['the sheet of an order', '.order-foot', '.order-foot', toSheet],
];

for (const [held, viewport] of [['upright', small.viewport], ['upright, a larger one,', larger[0]], ['sideways', sideways[0]]] as const)
  for (const [where, seat, low, goes] of places)
    if (!(held === 'sideways' && where === 'Fleet'))
      test(`On a phone held ${held} a work that calls while one reads ${where} is a row to press, with no key on it`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(viewport);
      await pocket(page);
      await bars(page);
      await called(page, goes);
      const card = page.locator(held === 'sideways' ? low : seat).locator(call(page));
      await expect(card).toBeInViewport({ ratio: 1 });
      await expect(card).toHaveText('Exporter les factures en CSV Il ne manque que ta fusion.', { useInnerText: true });
      /** It has a room of its own, never the one of what is read. */
      await expect(card).not.toHaveAttribute('data-free');
      for (const text of [1, 1.5, 2]) {
        if (text > 1) await enlarge(page, text / (text === 2 ? 1.5 : 1));
        /** With a larger text the talk beside a machine is lower there than one message: no ring is whole in it. */
        if (text > 1 && held === 'sideways' && where === 'a machine') expect.soft(await unfit(page), `${where}, ${text * 100} %`).toEqual([]);
        else await fits(page, `${where}, ${text * 100} %`);
        await expect(card).toBeInViewport({ ratio: 1 });
      }
      await expect(async () => {
        await card.locator('[data-part=call-open]').tap({ timeout: 500 });
        await expect(page.getByRole('article', { name: 'Exporter les factures en CSV' })).toBeVisible({ timeout: 500 });
      }).toPass();
      await expect(call(page)).toHaveCount(0);
    });

for (const [width, height] of [[390, 844], [360, 640], [844, 390], [667, 375]])
  test(`On a sheet the card stands over the one act of the order, and their foot takes half of a phone at most, ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await pocket(page);
    await bars(page);
    const { reviews, pr, evidence, tally, remarks } = ready();
    await called(page, toSheet, { phase: 'ready', who: 'owner', action: `merge ${pr!.url} on GitHub`, reviews, pr, evidence, tally, remarks });
    const foot = sheet(page).locator('.order-foot');
    await expect(foot.locator(call(page))).toBeInViewport({ ratio: 1 });
    await expect(foot.locator('[data-part=does]')).toBeInViewport({ ratio: 1 });
    await fits(page, `${width} × ${height}`);
    const [box, card, does] = await Promise.all([foot, call(page), foot.locator('[data-part=act]')].map(async (one) => (await one.boundingBox())!));
    expect(card.y + card.height).toBeLessThanOrEqual(does.y);
    expect(box.height).toBeLessThanOrEqual(height / 2);
  });

for (const [held, phone] of Object.entries({ upright, 'upright, a larger one,': larger, sideways }))
  for (const [who, box, goes] of [['Fleet', '[data-part=composer]', toExchange], ['an agent', '[data-part=subject] .foot', toAgent], ['the agent of an order', '.order-foot', toSheet]] as const)
    if (!(held === 'sideways' && who === 'Fleet'))
      test(`The card leaves as the keyboard of a phone held ${held} opens for a message to ${who}, comes back as it goes, and moves no field`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(phone[0]);
      await pocket(page);
      await bars(page);
      await called(page, goes);
      const field = page.locator(box).getByRole('textbox');
      await field.tap();
      await expect(field).toBeFocused();
      const rest = await restOf(field);
      /** Each size of the window, and whether the card is there in the frame that draws it. */
      await page.evaluate(() => {
        const frames: [number, boolean][] = [];
        Object.assign(window, { frames });
        addEventListener('resize', () => requestAnimationFrame(() => frames.push([innerHeight, !!document.querySelector('[data-part=call]')])));
      });
      await type(page, phone);
      await page.keyboard.insertText('Un mot');
      await expect(call(page)).toHaveCount(0);
      await expect.poll(() => clear(field)).toBe(true);
      await bars(page);
      await page.setViewportSize(phone[0]);
      await expect(call(page)).toBeInViewport({ ratio: 1 });
      expect(await page.evaluate(() => (window as unknown as { frames: unknown[] }).frames)).toEqual([[phone[1].height, false], [phone[0].height, true]]);
      await expect(field).toBeFocused();
      await expect(field).toHaveValue('Un mot');
      await expect.poll(() => clear(field)).toBe(true);
      if (held !== 'sideways') expect(await restOf(field)).toBe(rest);
    });

test('on a phone that draws late, a field shows over the keyboard before its first letter', { tag: '@flow' }, async ({ page }) => {
  /** React asks for its next drawing through a message to itself. */
  await page.addInitScript(() => {
    window.MessageChannel = class {
      port1 = { onmessage: null as null | (() => void) };
      port2 = { postMessage: () => void setTimeout(() => this.port1.onmessage?.(), 60) };
    } as never;
  });
  await page.setViewportSize({ width: 780, height: 360 });
  await pocket(page);
  await bars(page);
  const [field] = await fields['a correction'](page);
  await field.tap();
  await page.setViewportSize({ width: 780, height: 160 });
  await expect(page.getByRole('dialog', { name: 'Résultat de la PR' })).toHaveClass(/overflow-y-auto/);
  await expect
    .poll(() => field.evaluate((el) => {
      const { left, right, top } = el.getBoundingClientRect();
      return el.contains(document.elementFromPoint((left + right) / 2, top + 20));
    }), { timeout: 2000 })
    .toBe(true);
});

/** A small phone and a large one, once Android has taken the height of its keyboard. */
for (const high of [456, 590]) {
  test(`each field of a new order shows over its button in ${high} px, and so does a refusal`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: high });
    await pocket(page);
    await bars(page);
    const { chat } = await factory(page);
    await visit(page, 'Usine');
    await writes(page).tap();
    const send = page.getByRole('form').getByRole('button', { name: /^Lancer/ });
    for (const name of ['Demande', 'Résultat attendu', 'À ne pas changer', 'Nom du travail']) {
      const field = page.getByRole('form').getByRole('textbox', { name });
      await field.or(page.getByRole('form').getByRole('button', { name })).tap();
      await page.keyboard.insertText('mot');
      await expect.poll(() => clear(field), name).toBe(true);
      await expect.poll(() => clear(send), name).toBe(true);
    }
    await page.getByRole('form').getByLabel('Demande').tap();
    chat.factory.refusal = 'order start refused: the disk is full';
    await send.tap();
    const refusal = page.getByRole('form').getByRole('alert');
    await expect(refusal).toHaveText(/./);
    await expect.poll(() => clear(refusal)).toBe(true);
    await expect.poll(() => clear(send)).toBe(true);
  });
}

test('the keyboard opens for the owner who writes, never for the one who reads', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const adjust: Parameters<typeof open>[1] = ({ desktop, needsYou }) => {
    desktop.chiefStop = true;
    needsYou.questions.items = [];
  };
  const { chat } = await open(page, adjust, true, true, { prepare: (chat) => seedMessages(chat, 12) });
  await page.getByRole('button', { name: 'Échange', exact: true }).tap();
  await expect(page.locator('[data-part=message]').last()).toContainText('Tour 11');
  const field = page.getByRole('textbox', { name: 'Message au Chief' });
  await page.getByRole('main').evaluate((el) => (el.scrollTop = 0));
  const last = page.getByRole('button', { name: 'Dernier message' });
  await last.tap();
  await expect(last).toHaveCount(0);
  await expect(field).not.toBeFocused();

  chat.state.answering = true;
  await field.fill('Relance la CI');
  await page.getByRole('button', { name: 'Envoyer', exact: true }).tap();
  await page.getByRole('button', { name: 'Arrêter la réponse' }).tap();
  await expect(page.locator('[data-part=message]').last()).toContainText('Réponse arrêtée.');
  await expect(page.getByRole('button', { name: 'Arrêter la réponse' })).toHaveCount(0);
  await expect(field).not.toBeFocused();
});

test('Enter starts a line, the button sends, so does Ctrl Enter, and no key is offered', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const { chat } = await open(page, undefined, true, true);
  const calls = journal(chat);
  const field = page.getByRole('textbox', { name: 'Message au Chief' });
  await field.fill('Une ligne');
  await field.press('Enter');
  await field.pressSequentially('Une autre');
  await expect(field).toHaveValue('Une ligne\nUne autre');
  await page.getByRole('button', { name: 'Envoyer', exact: true }).tap();
  const sent = expect.poll(() => calls.flatMap((q) => q.message?.message ?? []));
  await sent.toEqual(['Une ligne\nUne autre']);
  await expect(field).toHaveValue('');
  await field.fill('Au clavier');
  await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeEnabled();
  await field.press('Control+Enter');
  await sent.toEqual(['Une ligne\nUne autre', 'Au clavier']);

  const keys = page.locator('kbd:visible');
  await page.locator('[data-part=close-exchange]').tap();
  await page.getByRole('radio').first().tap();
  await expect(page.getByRole('radio').first()).toBeChecked();
  await awake(page);
  await expect(keys).toHaveCount(0);
  const row = page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ });
  /** Once out of view, the question leaves its name among its acts: the card takes one more line before the finger comes. */
  await row.scrollIntoViewIfNeeded();
  await expect(page.locator('[data-part=request-acts] [data-variant=link]')).toBeVisible();
  await row.tap();
  await expect(page.getByRole('region', { name: 'PR GitHub' })).toBeVisible();
  await expect(keys).toHaveCount(0);
  await page.locator('[data-tab=day]').tap();
  await expect((await menu(page)).getByRole('menuitem', { name: 'Raccourcis' })).toHaveCount(0);
  await expect(keys).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Chercher' }).tap();
  await expect(page.getByRole('option').first()).toBeVisible();
  await expect(keys).toHaveCount(0);
});
