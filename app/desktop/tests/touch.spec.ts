import { expect, test, type Locator, type Page } from '@playwright/test';
import { afternoon, beside, day, every } from './beside';
import { order } from './factory';
import { entries } from './queue';
import { find, journal, menu, open, seedMessages, tool, tour, unmarked } from './rig';
import { bars, large, pocket, small, unfit } from './phone';

test.use({ ...small, timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const space = (page: Page, name: RegExp) => page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name });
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

const talk = (page: Page) =>
  open(page, undefined, true, false, {
    prepare: (chat) => {
      seedMessages(chat, 6);
      chat.turns.at(-1)!.reply = reply;
    },
  });

const factory = (page: Page) =>
  open(page, undefined, true, true, {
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
      const main = page.getByRole('main');
      await expect(main.getByRole('table')).toBeVisible();
      await fits(page, 'conversation');
      const slides = main.locator(':has(> table), pre').evaluateAll((all) => all.map((el) => el.scrollWidth > el.clientWidth));
      expect(await slides).toEqual([held !== 'sideways', true]);
      const picker = main.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
      await picker.scrollIntoViewIfNeeded();
      /** The field scrolls with the page there. What waits is told over it once out of view, and that moves it. */
      if (held === 'sideways') await expect(main.locator('[data-part=composer] [data-part=line]')).not.toBeEmpty();
      await picker.tap();
      await expect(page.getByRole('option').first()).toBeVisible();
      await fits(page, 'profiles');
    });

    test('fits its pages and a finger: the factory', { tag: '@flow' }, async ({ page }) => {
      await factory(page);
      await space(page, /^Usine/).tap();
      await expect(page.getByRole('list', { name: 'Ordres' })).toBeVisible();
      await fits(page, 'orders');
      for (const name of ['Terminés', /^Lignes/]) {
        await page.getByRole('navigation', { name: 'Vues de l’usine' }).getByRole('button', { name }).tap();
        await fits(page, String(name));
      }
      await page.getByRole('button', { name: 'Nouvel ordre' }).tap();
      await expect(page.getByRole('form', { name: 'Nouvel ordre' })).toBeVisible();
      await fits(page, 'new order');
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
      await expect(list.getByRole('button', { name: 'Refuser…' })).toBeVisible();
      await fits(page, 'proposal');
      await list.getByRole('button', { name: 'Refuser…' }).tap();
      await fits(page, 'refusal');
    });
  });

test('nothing stands under the bars of Android', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await bars(page);
  const between = (part: Locator) =>
    expect
      .poll(() => part.evaluate((el) => [el.getBoundingClientRect().top >= 32, el.getBoundingClientRect().bottom <= innerHeight - 24]))
      .toEqual([true, true]);
  await day(page, afternoon());
  await between(space(page, /^Fleet/));
  await between(page.locator('[data-part=composer] .composer-box'));
  await between(await menu(page));
  await page.keyboard.press('Escape');
  await tool(page, 'Diagnostic');
  await between(page.getByRole('dialog'));
  await page.keyboard.press('Escape');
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
  await list.getByRole('button', { name: 'Refuser…' }).tap();
  await expect(page.getByRole('alertdialog')).toBeVisible();
  /** The first one is hidden to a screen reader from there on. */
  for (const layer of await page.locator('[role=dialog], [role=alertdialog]').all()) {
    const { top, bottom, high } = await layer.evaluate((el) => ({ ...el.getBoundingClientRect().toJSON(), high: innerHeight }));
    expect(top).toBeGreaterThanOrEqual(32);
    expect(bottom).toBeLessThanOrEqual(high - 24);
  }
});

/** Whole in the window, with nothing over it. */
const clear = (part: Locator) =>
  part.evaluate((el) => {
    const { left, right, top, bottom } = el.getBoundingClientRect();
    return [top + 4, bottom - 4].every((y) => el.contains(document.elementFromPoint((left + right) / 2, y)));
  });

/** Where the owner writes, and what sends it. */
const fields: Record<string, (page: Page) => Promise<[field: Locator, send: Locator]>> = {
  async 'a message to Fleet'(page) {
    await talk(page);
    const foot = page.locator('[data-part=composer]');
    return [foot.getByRole('textbox'), foot.getByRole('button', { name: 'Envoyer' })];
  },
  async 'a message to an agent'(page) {
    await day(page, afternoon());
    await every(page);
    await page.getByRole('complementary').getByRole('listitem').getByRole('button').first().tap();
    return [beside(page).getByRole('textbox'), beside(page).getByRole('button', { name: 'Envoyer' })];
  },
  async 'a free answer'(page) {
    await open(page, undefined, true, true);
    const card = page.locator('[data-part=ask-decision]');
    await card.locator('[data-option-other]').tap();
    return [card.getByRole('textbox'), card.getByRole('button', { name: 'Continuer' })];
  },
  async 'the reason of a refusal'(page) {
    const { list } = await requests(page);
    await list.locator('[data-reference]').first().tap();
    await list.getByRole('button', { name: 'Refuser…' }).tap();
    const ask = page.getByRole('alertdialog');
    return [ask.getByRole('textbox'), ask.getByRole('button', { name: 'Refuser' })];
  },
  async 'a new order'(page) {
    await factory(page);
    await space(page, /^Usine/).tap();
    await page.getByRole('button', { name: 'Nouvel ordre' }).tap();
    const form = page.getByRole('form', { name: 'Nouvel ordre' });
    return [form.getByLabel('Demande'), form.getByRole('button', { name: /^Lancer/ })];
  },
  async 'a correction'(page) {
    await open(page, undefined, true, true);
    await space(page, /^Mes PR/).tap();
    await page.getByText('Affiner les droits').tap();
    await page.getByRole('button', { name: 'Voir le résultat' }).tap();
    await page.getByText('Demander une correction').tap();
    const dialog = page.getByRole('dialog', { name: 'Résultat de la PR' });
    return [dialog.getByRole('textbox', { name: 'Ce qui doit changer' }), dialog.getByRole('button', { name: 'Envoyer à l’agent' })];
  },
};

for (const [what, reach] of Object.entries(fields)) {
  test(`the keyboard covers neither ${what} nor its button`, { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await bars(page);
    const [field, send] = await reach(page);
    await field.tap();
    /** Android shortens the page by the height of its keyboard. */
    await page.setViewportSize({ width: 360, height: 456 });
    await expect.poll(() => clear(field)).toBe(true);
    for (const words of ['Un mot', 'Une phrase assez longue pour prendre plusieurs lignes. '.repeat(6)]) {
      await page.keyboard.insertText(words);
      await expect.poll(() => clear(field)).toBe(true);
      await expect.poll(() => clear(send)).toBe(true);
    }
  });

  test(`sideways, ${what} still shows over the keyboard`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 360 });
    await pocket(page);
    await bars(page);
    const [field] = await reach(page);
    await field.tap();
    await page.setViewportSize({ width: 780, height: 160 });
    await page.keyboard.insertText('Un mot');
    /** At least its first line. */
    await expect
      .poll(() => field.evaluate((el) => {
        const { left, right, top } = el.getBoundingClientRect();
        return el.contains(document.elementFromPoint((left + right) / 2, top + 20));
      }))
      .toBe(true);
  });
}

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
    await space(page, /^Usine/).tap();
    await page.getByRole('button', { name: 'Nouvel ordre' }).tap();
    const send = page.getByRole('form').getByRole('button', { name: /^Lancer/ });
    for (const name of ['Demande', 'Résultat attendu', 'À ne pas changer', 'Nom']) {
      const field = page.getByRole('form').getByLabel(name);
      await field.tap();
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
  await expect(page.locator('[data-part=message]').last()).toContainText('Tour 11');
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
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
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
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
  await page.getByRole('radio').first().tap();
  await expect(keys).toHaveCount(0);
  await space(page, /^Mes PR/).tap();
  await expect(page.getByRole('checkbox', { name: 'Dernière heure' })).toBeVisible();
  await expect(keys).toHaveCount(0);
  await expect((await menu(page)).getByRole('menuitem', { name: 'Raccourcis' })).toHaveCount(0);
  await expect(keys).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Rechercher' }).tap();
  await expect(page.getByRole('option').first()).toBeVisible();
  await expect(keys).toHaveCount(0);
});
