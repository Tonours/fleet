import { expect, test, type Locator, type Page } from '@playwright/test';
import { beside, day, every, morning } from './beside';
import { order } from './factory';
import { entries } from './queue';
import { find, open, result } from './rig';

/** Somewhere the owner writes, once all that its act waits for is there but its texts. */
interface Place {
  open(page: Page): Promise<Locator>;
  act: string | RegExp;
  /** Each text by its name, with the most that the daemon takes of it when it counts it whole. */
  texts: Record<string, number | undefined>;
  /** Enter sends a message. Anywhere else it starts a line. */
  message?: true;
}

const now = Date.parse('2026-12-15T10:00:00Z');
const tab = (page: Page, name: RegExp) => page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name });

async function factory(page: Page) {
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: (chat) =>
      Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        expects: true,
        orders: [order('export', 'building', now, { title: 'Exporter', acts: ['suspend', 'abandon'], who: 'owner', action: 'answer it' })],
      }),
  });
  await tab(page, /^Usine/).click();
  return { ...rig, view: page.getByRole('region', { name: 'Usine', exact: true }) };
}

async function ends(page: Page, how: string) {
  const { view } = await factory(page);
  await view.getByRole('button', { name: how }).click();
  return page.getByRole('alertdialog');
}

/** Every text of the window. A new one joins with one line. */
const places: Record<string, Place> = {
  'a message to Fleet': {
    async open(page) {
      await open(page, undefined, true, true);
      return page.locator('[data-part=composer]');
    },
    act: 'Envoyer',
    texts: { 'Message à Fleet': 8192 },
    message: true,
  },
  'a message to an agent': {
    async open(page) {
      await day(page, morning());
      const list = await every(page);
      await list.getByRole('listitem').getByRole('button').filter({ hasText: 'Iris' }).first().click();
      await beside(page).getByRole('button', { name: /^Écrire à l’agent/ }).click();
      return beside(page);
    },
    act: /^Envoyer/,
    texts: { 'Message direct à': 8192 },
    message: true,
  },
  'an answer': {
    async open(page) {
      await open(page, undefined, true, true);
      const card = page.locator('[data-part=ask-decision]');
      await card.locator('[data-option-other]').click();
      return card;
    },
    act: 'Continuer',
    texts: { 'Autre réponse': 4096 },
  },
  'a detail beside a choice': {
    async open(page) {
      await open(page, undefined, true, true);
      const card = page.locator('[data-part=ask-decision]');
      await card.getByRole('radio', { name: /Griser/ }).check();
      await card.getByRole('button', { name: 'Ajouter une précision' }).click();
      return card;
    },
    act: 'Continuer',
    texts: { 'Précision (facultative)': 4096 - '[grey] Griser le bouton Exporter\n'.length },
  },
  'an order': {
    async open(page) {
      const { view } = await factory(page);
      await view.getByRole('button', { name: 'Nouvel ordre' }).click();
      return page.getByRole('form', { name: 'Nouvel ordre' });
    },
    act: /^Lancer/,
    texts: { Demande: 64 * 1024, 'Résultat attendu': 300, 'À ne pas changer': 300 },
  },
  'the line of a project': {
    async open(page) {
      const { view } = await factory(page);
      await view.getByRole('button', { name: /^Lignes/ }).click();
      await view.getByRole('button', { name: 'Ajouter une étape' }).click();
      await view.getByLabel('Nom de l’étape 1').fill('changelog');
      return view.getByRole('article', { name: 'Ligne de web' });
    },
    act: /^Revoir/,
    texts: { 'Consignes pour l’agent': undefined, 'Ce que demande l’étape 1': 300, 'Fichiers et dossiers réservés': undefined },
  },
  'why an order waits': { open: (page) => ends(page, 'Suspendre…'), act: 'Suspendre', texts: { Pourquoi: 1000 } },
  'why an order ends': { open: (page) => ends(page, 'Abandonner…'), act: 'Abandonner', texts: { Pourquoi: 1000 } },
  'why a proposal is refused': {
    async open(page) {
      await open(page, undefined, true, true, {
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
      });
      await find(page, 'Toutes les demandes');
      await page.locator('[data-reference]').first().click();
      await page.getByRole('button', { name: 'Refuser…' }).click();
      const question = page.getByRole('alertdialog');
      await question.getByLabel('Raison').selectOption({ index: 1 });
      return question;
    },
    act: 'Refuser',
    texts: { 'Précision, facultative': 1000 },
  },
  'a correction': {
    async open(page) {
      const { dialog } = await result(page);
      await dialog.getByText('Demander une correction').click();
      return dialog;
    },
    act: 'Envoyer à l’agent',
    texts: { 'Ce qui doit changer': 4096 },
  },
  'a check': {
    async open(page) {
      const { dialog } = await result(page);
      await dialog.getByRole('button', { name: 'Ajouter une vérification' }).click();
      return dialog;
    },
    act: 'Enregistrer mon observation',
    texts: { Scénario: 180, 'Étapes suivies': 2048, 'Comportement observé': 4096 },
  },
  'a request for a review': {
    async open(page) {
      const { dialog } = await result(page);
      await dialog.getByText('Demander une review').click();
      await dialog.getByLabel('Destinataire Slack').selectOption('dm:lea');
      return dialog;
    },
    act: 'Relire la demande',
    texts: { 'Message de review': 1200 },
  },
};

/** A field is as high as its text, up to the limit of its style. Past it, it scrolls to the line that was just typed. */
const shown = (field: Locator) =>
  field.evaluate((el: HTMLElement) => {
    const { maxHeight, lineHeight } = getComputedStyle(el);
    return {
      whole: el.scrollHeight <= el.clientHeight || el.offsetHeight >= parseFloat(maxHeight) - 1,
      end: el.scrollHeight - el.clientHeight - el.scrollTop < parseFloat(lineHeight),
    };
  });

for (const [name, { open, act, texts, message }] of Object.entries(places)) {
  test(`${name} grows with its text, keeps one that is too long, and leaves with Ctrl Enter`, { tag: '@flow' }, async ({ page }) => {
    const place = await open(page);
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
    for (const [text, most] of Object.entries(texts)) {
      const field = place.getByLabel(text);
      await field.press('End');
      await field.press(message ? 'Shift+Enter' : 'Enter');
      await expect(field, text).toHaveValue('Un mot\n');
      const heights: number[] = [];
      for (const lines of [3, 12, 60]) {
        await field.fill('Une ligne\n'.repeat(lines - 1) + 'La dernièr');
        await field.press('e');
        await expect.poll(() => shown(field), `${text}, ${lines} lines`).toEqual({ whole: true, end: true });
        heights.push((await field.boundingBox())!.height);
      }
      expect(heights[1], text).toBeGreaterThan(heights[0]);

      if (most) {
        await field.fill('a'.repeat(most + 12));
        await expect(place, text).toContainText('12 caractères de trop.');
        await expect(field).toHaveAttribute('aria-invalid', 'true');
        await expect(send).toBeDisabled();
        await field.press('Control+Enter');
        expect((await field.inputValue()).length, text).toBe(most + 12);
      }

      await field.fill('Un mot');
      await expect.poll(async () => (await field.boundingBox())!.height, text).toBeLessThan(heights[1]);
      await expect(place, text).not.toContainText('de trop.');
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

for (const [name, text] of [['an answer', 'Autre réponse'], ['a message to Fleet', 'Message à Fleet']])
  test(`a candidate dropped with Escape leaves ${name} as it was`, { tag: '@flow' }, async ({ page }) => {
    const field = (await places[name].open(page)).getByLabel(text);
    await field.focus();
    await field.dispatchEvent('keydown', { key: 'Escape', keyCode: 229 });
    await expect(field).toBeFocused();
    await field.press('Escape');
    await expect(page.locator('textarea:focus')).toHaveCount(0);
  });

test('Enter in the name of an order launches nothing, and still takes a candidate', { tag: '@flow' }, async ({ page }) => {
  const { chat, view } = await factory(page);
  await view.getByRole('button', { name: 'Nouvel ordre' }).click();
  const form = page.getByRole('form', { name: 'Nouvel ordre' });
  await form.getByLabel('Demande').fill('Réparer la page');
  const goesOn = await form.getByLabel('Nom').evaluate((el) =>
    [{ isComposing: true }, { keyCode: 229 }, {}].map((state) =>
      el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true, ...state })),
    ),
  );
  expect(goesOn).toEqual([true, true, false]);
  await form.getByLabel('Nom').press('Enter');
  await expect(form.getByLabel('Nom')).toHaveValue('reparer-la-page');
  await form.getByLabel('Nom').press('Control+Enter');
  await expect.poll(() => chat.factory.acted.filter(({ act }) => act === 'start').length).toBe(1);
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
