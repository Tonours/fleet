import { expect, test, type Locator, type Page } from '@playwright/test';
import { beside, cause, day, morning, name, place as placeAsk } from './beside';
import { order } from './factory';
import { entries } from './queue';
import { awake, call, confirm, find, here, hide, invitation, journal, machine, menu, open, poll, projectPage, request, result, seedMessages, sends, source, today, tool, toProject, visit } from './rig';
import { act, contested, look, other, read as readSheet, sheet, title } from './sheet';
import { finger, heard, large, pocket, small } from './phone';
import { changed, pulls } from './pull';
import type { Reading } from '../src/desktop';

const now = Date.parse('2026-12-15T10:00:00Z');
const field = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
const notes = { name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('À relire') };

const words = {
  locked: 'Téléphone verrouillé, rien n’est parti. Déverrouille-le, puis recommence.',
  canceled: 'Empreinte annulée, rien n’est parti.',
  invalidated:
    'Les empreintes de ce téléphone ont changé, rien n’est parti. Pour l’appairer à nouveau, choisis « Oublier cet ordinateur » dans le menu.',
};

type Rig = Awaited<ReturnType<typeof open>>;
interface Sending {
  rig: Rig;
  /** The request that a key of the phone signs. */
  request: string;
  /** The request that leaves last, when it is another one. */
  leaves?: string;
  /** With clicks: the app drops the second one of two taps as quick as these. */
  send: () => Promise<unknown>;
  /** What the owner was deciding is still there. */
  kept: () => Promise<unknown>;
  done: () => Promise<unknown>;
}

async function proposal(page: Page) {
  const rig = await open(page, undefined, true, true, {
    now,
    eligible: false,
    prepare: ({ queue }) => {
      queue.enabled = true;
      queue.items = entries('proposal', 3, now, 'p');
      queue.proposals = {
        p0: {
          ...{ id: 'p0', agent: 'ops', project: 'portail', tool: 'github.comment', summary: 'Répondre à la review' },
          ...{ args: { body: 'Une ligne\n'.repeat(60) }, preconditions: [], status: 'pending' },
          ...{ createdAt: new Date(now - 60_000).toISOString(), expiresAt: new Date(now + 3_600_000).toISOString() },
        },
      };
    },
  });
  await find(page, 'Toutes les demandes');
  const list = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await list.locator('[data-reference]').first().tap();
  await expect(list.getByRole('radio', { name: /Approuver/ })).toBeVisible();
  return { rig, list };
}

const orders = (page: Page, hold?: string, today = false) =>
  open(page, undefined, true, true, {
    now,
    today,
    prepare: ({ factory }) =>
      void Object.assign(factory, { enabled: true, acts: true, expects: true, orders: [order('export', 'reviewing', now, { title: 'Exporter', ...(hold && { who: 'owner', hold, action: hold }) })] }),
  });

async function factory(page: Page, hold?: string) {
  const rig = await orders(page, hold);
  return { rig, view: page.locator('[data-part=new-work-page]') };
}

/** What is read again and again while it shows, with the request that reads it. */
const readings: Record<string, [string, (page: Page) => Promise<Rig>]> = {
  'what the Chief answers': [
    'conversation',
    (page) =>
      open(page, undefined, true, true, {
        prepare: (chat) => {
          seedMessages(chat, 1);
          Object.assign(chat.turns[0], { state: 'pending', reply: null, finished: null });
        },
      }),
  ],
  'an open order': ['orders', async (page) => (await factory(page)).rig],
  'an agent at work': [
    'agent-stream',
    async (page) => {
      const rig = await day(page, morning());
      await find(page, 'Nora');
      return rig;
    },
  ],
};

const senders: Record<string, (page: Page) => Promise<Sending>> = {
  async 'an approval'(page) {
    const { rig, list } = await proposal(page);
    await list.getByRole('radio', { name: /Approuver/ }).check();
    const approve = list.getByRole('button', { name: 'Approuver…' });
    return {
      ...{ rig, request: 'proposal' },
      async send() {
        await approve.tap();
        await confirm(page, 'Approuver');
      },
      async kept() {
        await confirm(page, 'Annuler');
        await expect(approve).toBeInViewport();
        await expect(approve).not.toHaveAttribute('aria-disabled', 'true');
      },
      done: () => expect(list.getByText('Proposition approuvée. Son action attend que Fleet l’exécute.')).toBeVisible(),
    };
  },
  async 'a refusal and its reason'(page) {
    const { rig, list } = await proposal(page);
    await list.getByRole('radio', { name: /Refuser/ }).check();
    await list.getByRole('combobox', { name: 'Raison' }).selectOption('unneeded');
    await list.getByRole('textbox').fill('Déjà fait');
    const refuse = () => list.getByRole('button', { name: 'Refuser…' }).tap();
    await refuse();
    await confirm(page, 'Annuler');
    return {
      ...{ rig, request: 'proposal' },
      async send() {
        await refuse();
        await confirm(page, 'Refuser');
      },
      async kept() {
        await confirm(page, 'Annuler');
        await expect(list.getByRole('combobox', { name: 'Raison' })).toHaveValue('unneeded');
        await expect(list.getByRole('textbox')).toHaveValue('Déjà fait');
      },
      done: () => expect(list.getByText('Proposition refusée.')).toBeVisible(),
    };
  },
  async 'an answer'(page) {
    const rig = await day(page, morning());
    const choice = request(page).getByRole('radio', { name: /^Retirer le test/ });
    await choice.tap();
    await awake(page);
    return {
      ...{ rig, request: 'answer' },
      send: () => request(page).getByRole('button', { name: sends }).click(),
      kept: () => expect(choice).toBeChecked(),
      done: () => expect(page.locator('[data-part=answered]')).toHaveCount(1),
    };
  },
  async 'a message to Fleet'(page) {
    const rig = await open(page, undefined, true, true);
    await field(page).fill('Relance la CI');
    return {
      ...{ rig, request: 'message' },
      send: () => page.getByRole('button', { name: 'Envoyer', exact: true }).click(),
      kept: () => expect(field(page)).toHaveValue('Relance la CI'),
      done: () => expect(page.locator('[data-part=message]').last()).toContainText('Relance la CI'),
    };
  },
  async 'a message and its file'(page) {
    const rig = await open(page, undefined, true, true);
    await field(page).fill('À relire');
    await page.locator('input[type=file]').first().setInputFiles(notes);
    return {
      ...{ rig, request: 'save_attachments', leaves: 'message' },
      send: () => page.getByRole('button', { name: 'Envoyer', exact: true }).click(),
      async kept() {
        await expect(field(page)).toHaveValue('À relire');
        await expect(page.locator('[data-part=composer]').getByText('notes.txt')).toBeVisible();
      },
      async done() {
        await expect(page.locator('[data-part=message]').last()).toContainText('À relire');
        expect(rig.attachmentsSaved).toHaveLength(1);
      },
    };
  },
  async 'a message to an agent'(page) {
    const rig = await day(page, morning());
    await find(page, 'Nora');
    const box = beside(page).getByRole('textbox', { name: 'Message direct à Nora' });
    await box.fill('Quel test échoue ?');
    return {
      ...{ rig, request: 'agent-message' },
      send: () => beside(page).getByRole('button', { name: 'Envoyer' }).click(),
      kept: () => expect(box).toHaveValue('Quel test échoue ?'),
      done: () => expect(box).toHaveValue(''),
    };
  },
  async 'a new order'(page) {
    const { rig, view } = await factory(page);
    await page.getByRole('button', { name: 'Nouveau travail' }).tap();
    const text = view.getByLabel('Demande');
    await text.fill('Réparer la redirection');
    return {
      ...{ rig, request: 'order' },
      send: () => view.getByRole('button', { name: 'Lancer sur web' }).click(),
      kept: () => expect(text).toHaveValue('Réparer la redirection'),
      done: () => expect(title(page)).toHaveText('Réparer la redirection'),
    };
  },
  async 'the end of an order and its reason'(page) {
    const { rig } = await factory(page);
    await look(page, 'Exporter');
    const end = async () => (await other(page, 'Abandonner…')).tap();
    const question = page.getByRole('alertdialog');
    await end();
    await question.getByLabel('Pourquoi').fill('Plus utile');
    await confirm(page, 'Annuler');
    return {
      ...{ rig, request: 'order' },
      async send() {
        await end();
        await confirm(page, 'Abandonner');
      },
      async kept() {
        await expect(question.getByLabel('Pourquoi')).toHaveValue('Plus utile');
        await confirm(page, 'Annuler');
      },
      done: () => expect(act(page).getByRole('button', { name: 'Abandonné' })).toBeVisible(),
    };
  },
  async 'the end of a work, asked from the day'(page) {
    const rig = await orders(page, undefined, true);
    const [question, end] = [page.getByRole('alertdialog'), page.getByRole('menuitem', { name: 'Abandonner…' })];
    const row = page.locator('[data-part=day] [data-item]').filter({ hasText: 'Exporter' });
    await expect(row).toBeVisible();
    await row.scrollIntoViewIfNeeded();
    const { x, y } = (await row.boundingBox())!;
    const hand = await finger(page);
    await hand.down({ x: x + 60, y: y + 12 });
    await expect(end).toBeVisible();
    await hand.up();
    await end.tap();
    await question.getByLabel('Pourquoi').fill('Plus utile');
    return {
      ...{ rig, request: 'order' },
      send: () => question.getByRole('button', { name: 'Abandonner', exact: true }).click(),
      kept: () => expect(question.getByLabel('Pourquoi')).toHaveValue('Plus utile'),
      done: () => expect(question).toHaveCount(0),
    };
  },
  async 'the line of a project'(page) {
    const { rig } = await factory(page);
    const view = await toProject(page);
    await view.getByRole('button', { name: 'Changer · Code' }).tap();
    const text = view.getByLabel('Consignes pour l’agent');
    await text.fill('Utilise npm.');
    await view.getByRole('button', { name: 'Revoir le changement' }).tap();
    return {
      ...{ rig, request: 'line' },
      send: () => view.getByRole('button', { name: 'Enregistrer' }).click(),
      kept: () => expect(view.getByLabel('Changements')).toContainText('Utilise npm.'),
      done: () => expect(view.getByText(/Les prochains travaux suivront ces étapes/)).toBeVisible(),
    };
  },
  async 'a correction'(page) {
    const { dialog, ...rig } = await result(page);
    await dialog.getByText('Demander une correction').tap();
    const text = dialog.getByRole('textbox', { name: 'Ce qui doit changer' });
    await text.fill('Garde le filtre');
    return {
      ...{ rig, request: 'proof' },
      send: () => dialog.getByRole('button', { name: 'Envoyer à l’agent' }).click(),
      kept: () => expect(text).toHaveValue('Garde le filtre'),
      done: () => expect(text).toHaveCount(0),
    };
  },
  async 'a request for a review'(page) {
    const { panel, send, ...rig } = await invitation(page);
    return {
      ...{ rig, request: 'review' },
      async send() {
        await send.click();
        await confirm(page, 'Envoyer la demande');
      },
      async kept() {
        await confirm(page, 'Annuler');
        await expect(panel.getByText('Peux-tu vérifier les droits ?')).toBeVisible();
      },
      done: () => expect(panel.getByText('Retirer le suivi')).toBeVisible(),
    };
  },
};

/** The acts that last, with the request that carries each and the part of the page where it is. */
interface Lasting {
  rig: Rig;
  asks: string;
  row: Locator;
  act: Locator;
  /** How high it is. */
  high?: number;
  /** It says why it did not leave with the question, which is read again. */
  asked?: boolean;
}
const lasting: Record<string, (page: Page) => Promise<Lasting>> = {
  async 'the launch of an order'(page) {
    const { rig, view } = await factory(page);
    await page.getByRole('button', { name: 'Nouveau travail' }).tap();
    await view.getByLabel('Demande').fill('Réparer la redirection');
    const row = view.locator('[data-part=sends]');
    return { rig, asks: 'order', row, act: row.getByRole('button') };
  },
  async 'the restart of an order'(page) {
    const { rig } = await factory(page, 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`');
    await look(page, 'Exporter');
    const row = sheet(page).getByRole('listitem').filter({ has: page.getByRole('heading', { name: 'Relancer la relecture' }) });
    return { rig, asks: 'order', row, act: row.getByRole('button', { name: /^(Relanc|Vérifier l’envoi)/ }), high: 48 };
  },
  async 'the launch of an improvement'(page) {
    const { rig, view } = await factory(page);
    const found = (id: string, title: string) => ({
      ...{ id, target: 'web', title, cause: 'Chaque agent cherche la commande.', request: 'Écris la commande dans le README.' },
      ...{ proof: 'Le prochain ordre la lance du premier coup.', evidence: [], state: 'open' as const, work: null },
    });
    rig.chat.factory.study = { every: 10, unread: 3, last: null, improvements: [found('i1-1', 'Dire comment lancer les tests'), found('i1-2', 'Raccourcir la consigne')] };
    await page.clock.runFor(21_000);
    await toProject(page);
    const row = projectPage(page).getByRole('listitem').filter({ hasText: 'Raccourcir' });
    return { rig, asks: 'order', row, act: row.getByRole('button', { name: /^(Lanc|Vérifier l’envoi)/ }) };
  },
  async 'an order that the Chief wrote'(page) {
    const rig = await open(page, undefined, true, true, {
      now,
      prepare: ({ factory, turns }) => {
        Object.assign(factory, { enabled: true, acts: true, orders: [] });
        turns.push({
          ...{ operation: 'op-1', conversation: 'global', seq: 1, previous: 0, recipient: 'chief-of-staff', message: 'Écris l’ordre.' },
          ...{ sent: now - 60_000, state: 'answered', finished: now - 50_000 },
          reply: 'Je te propose ceci.\n\n```ordre\nprojet: web\nnom: menu-clavier\n\nOuvrir le menu au clavier\n```',
        });
      },
    });
    const exchange = page.locator('[data-part=open-exchange]');
    if (await exchange.isVisible()) await exchange.tap();
    const row = page.getByRole('region', { name: 'Ordre écrit par le Chief : menu-clavier' });
    return { rig, asks: 'order', row, act: row.getByRole('button') };
  },
  async 'an answer'(page) {
    const rig = await day(page, morning());
    await request(page).getByRole('radio', { name: /^Retirer le test/ }).tap();
    await request(page).getByRole('heading').first().scrollIntoViewIfNeeded();
    const row = request(page).locator('[data-part=request-acts]');
    return { rig, asks: 'answer', row, act: row.getByRole('button').first(), asked: true };
  },
};

test.describe('a phone', () => {
  test.use({ ...small, timezoneId: 'Europe/Paris' });

  for (const [what, prepare] of Object.entries(lasting))
    for (const [held, viewport] of [['upright', small.viewport], ['sideways', { width: 780, height: 360 }]] as const)
      test(`what an act waits for stands over it, and leaves it whole under the finger: ${what}, ${held}`, { tag: '@flow' }, async ({ page }) => {
        await page.setViewportSize(viewport);
        await page.clock.install({ time: now });
        await pocket(page);
        const { rig, asks, row, act, high = 44, asked } = await prepare(page);
        await act.scrollIntoViewIfNeeded();
        await page.clock.pauseAt(now + 60_000);
        const call = rig.holdRequest(asks);
        await act.tap();
        await expect.poll(call.waiting).toBe(true);
        const before = (await act.boundingBox())!;
        const line = row.locator('[data-part=waiting-line]');
        const holds = async (says: string) => {
          await expect(line).toContainText(says);
          const [over, under] = [(await line.boundingBox())!, (await act.boundingBox())!];
          expect(over.y + over.height, says).toBeLessThanOrEqual(under.y);
          expect(over.x, says).toBe(under.x);
          expect({ ...under, y: 0 }, says).toEqual({ ...before, y: 0, height: high });
          expect(Math.abs(under.y - before.y), says).toBeLessThan(1);
          for (const part of [line, act]) await expect(part).toBeInViewport({ ratio: 1 });
        };
        await page.clock.runFor(4000);
        await holds('Tu peux aller ailleurs');
        await page.clock.runFor(12_000);
        await holds('Le vérifier ne l’envoie pas une deuxième fois.');
        expect((await line.getByText(/^1\d s$/).boundingBox())!.height, 'its seconds hold on one line').toBeLessThan(24);
        expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
        if (asked) return;
        call.release('rejected');
        await holds('Pas parti : Fleet l’a refusé.');
        const starts = await line.getByText('Pas parti').evaluate((said) => {
          const words = document.createRange();
          words.selectNodeContents(said.lastChild!);
          return [...words.getClientRects()].map(({ left }) => Math.round(left));
        });
        expect(new Set(starts).size, 'its lines start under one another').toBe(1);
      });

  /** With the room that is left under it, when it is not pinned. */
  for (const [where, viewport, room] of [
    ['pinned over its page', { width: 780, height: 360 }],
    ['at the end of its page', small.viewport, 1e6],
    ['just over the place where it is pinned', small.viewport, 20],
  ] as [string, { width: number; height: number }, number?][])
    test(`the act of a launch stays where it is while it waits: ${where}`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(viewport);
      await page.clock.install({ time: now });
      await pocket(page);
      const { rig, asks, row, act } = await lasting['the launch of an order'](page);
      await page.clock.runFor(1000);
      if (room) {
        await page.getByLabel('Demande').fill('Réparer la redirection.\n'.repeat(9));
        await row.evaluate((el, room) => {
          const page = el.closest('.scroller')!;
          page.scrollTo(0, 1e6);
          page.scrollTop -= Math.max(0, page.getBoundingClientRect().bottom - el.getBoundingClientRect().bottom - room);
        }, room);
      }
      const call = rig.holdRequest(asks);
      await act.tap();
      await expect.poll(call.waiting).toBe(true);
      /** Under what is pinned, nothing scrolls. */
      const stands = async () => [await act.boundingBox(), !room && (await row.evaluate((el) => el.closest('.scroller')!.scrollTop))];
      const before = await stands();
      const stays = async (says: string) => {
        const line = row.locator('[data-part=waiting-line]');
        await expect(line).toContainText(says);
        await expect(line).toBeInViewport({ ratio: 1 });
        expect(await stands(), says).toEqual(before);
      };
      await page.clock.runFor(4000);
      await stays('Tu peux aller ailleurs');
      await page.clock.runFor(12_000);
      await stays('Le vérifier ne l’envoie pas une deuxième fois.');
      call.release('rejected');
      await stays('Pas parti : Fleet l’a refusé.');
    });

  test('the act of a launch whose whole page is in sight gives its place to the line once, and stays while it waits', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(large.viewport);
    await page.clock.install({ time: now });
    await pocket(page);
    const { rig, asks, row, act } = await lasting['the launch of an order'](page);
    await page.clock.runFor(1000);
    const line = row.locator('[data-part=waiting-line]');
    const top = async (part: Locator) => (await part.boundingBox())!.y;
    const first = await top(act);
    const call = rig.holdRequest(asks);
    await act.tap();
    await expect.poll(call.waiting).toBe(true);
    await page.clock.runFor(4000);
    await expect(line).toContainText('Tu peux aller ailleurs');
    expect(await top(line)).toBe(first);
    const then = await top(act);
    await page.clock.runFor(12_000);
    await expect(line).toContainText('Le vérifier ne l’envoie pas une deuxième fois.');
    expect(await top(act)).toBe(then);
    call.release('rejected');
    await expect(line).toContainText('Pas parti : Fleet l’a refusé.');
    expect(await top(line), 'why it did not leave stands there too').toBe(first);
  });

  test('the line of an act that stands at the top of its page stays in sight', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 480 });
    await page.clock.install({ time: now });
    await pocket(page);
    const { rig, asks, row, act } = await lasting['the launch of an improvement'](page);
    const { improvements } = rig.chat.factory.study!;
    /** With what follows it, its page can go on until it is at the top. */
    for (const id of ['i1-3', 'i1-4', 'i1-5']) improvements.push({ ...improvements[0], id, title: `Autre amélioration, ${id}` });
    const view = projectPage(page);
    await page.clock.runFor(21_000);
    await expect(view.getByText('Autre amélioration')).toHaveCount(3);
    const under = async (part: Locator) => (await part.boundingBox())!.y - (await view.boundingBox())!.y;
    await page.clock.runFor(1000);
    await view.evaluate((el, by) => (el.scrollTop += by), (await under(act)) - 4);
    expect(await under(act)).toBeCloseTo(4, 0);
    const call = rig.holdRequest(asks);
    await act.tap();
    await expect.poll(call.waiting).toBe(true);
    await page.clock.runFor(4000);
    const line = row.locator('[data-part=waiting-line]');
    await expect(line).toContainText('Tu peux aller ailleurs');
    expect(await under(line)).toBeGreaterThanOrEqual(0);
  });

  for (const [what, prepare] of Object.entries(senders))
    test(`${what} stays with the owner until the phone signs it, then leaves once`, { tag: '@flow' }, async ({ page }) => {
      await pocket(page);
      const { rig, request, leaves = request, send, kept, done } = await prepare(page);
      const calls = journal(rig.chat);
      const sent = () => calls.flatMap((call) => Object.entries(call)).filter(([name]) => name === leaves);
      for (const [failure, text] of Object.entries(words)) {
        const held = rig.holdRequest(request);
        await send();
        await expect.poll(held.waiting).toBe(true);
        held.release(failure);
        /** A question says it over its page. */
        await expect(page.getByText(text, { exact: true }).last()).toBeInViewport({ ratio: 1 });
        await kept();
        expect(held.calls()).toBe(1);
      }
      expect(sent()).toEqual([]);
      await send();
      await done();
      /** What is read again after it has another action. */
      const actions = sent().map(([, asked]) => Object(asked).action);
      expect(actions.filter((action) => action === actions[0]).length).toBe(1);
    });

  test('a message that waits for its turn stops with the reason, and goes on when the owner says so', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const rig = await open(page, undefined, true, true, {
      prepare: (chat) => {
        seedMessages(chat, 1);
        Object.assign(chat.turns[0], { state: 'pending', reply: null, finished: null });
      },
    });
    const queue = page.getByRole('region', { name: 'Messages en file' });
    await field(page).fill('Puis les tests');
    await page.getByRole('button', { name: 'Mettre en file' }).click();
    await expect(queue).toBeVisible();
    const held = rig.holdRequest('message');
    Object.assign(rig.chat.turns[0], { state: 'answered', reply: 'Terminé', finished: Date.now() });
    await expect.poll(held.waiting, { timeout: 15_000 }).toBe(true);
    held.release('locked');
    await expect(page.getByText(words.locked)).toBeVisible();
    expect(rig.chat.turns).toHaveLength(1);
    await page.getByRole('button', { name: 'Reprendre' }).click();
    await expect.poll(() => rig.chat.turns.map(({ message }) => message)).toEqual(['Tour 0', 'Puis les tests']);
  });

  for (const [failure, title, says] of [
    ['offline', 'Hors connexion', 'atelier doit être allumé, et Tailscale actif sur ce téléphone.'],
    ['locked', 'Téléphone verrouillé', 'Déverrouille-le. Nouvelle tentative automatique.'],
    ['refused', 'Accès refusé par Fleet', 'atelier n’accepte plus ce téléphone. S’il y a été révoqué, choisis « Oublier cet ordinateur »'],
    ['invalidated', 'Appairage à refaire', 'Les empreintes de ce téléphone ont changé. Oublie cet ordinateur, puis appaire-le à nouveau.'],
  ] as const)
    test(`a phone that reads nothing says what to do: ${failure}`, { tag: '@flow' }, async ({ page }) => {
      await pocket(page, { phone_forget: () => null });
      const { options } = await open(page, undefined, true, true);
      options.failure = failure;
      await page.reload();
      const main = page.getByRole('main');
      await expect(main.getByRole('heading', { name: title })).toBeVisible();
      await expect(main).toContainText(says);
      if (failure === 'invalidated') {
        await main.getByRole('button', { name: 'Oublier cet ordinateur' }).tap();
        await confirm(page, 'Oublier');
        await expect(page.getByRole('heading', { name: 'Appairer ce téléphone' })).toBeVisible();
        return;
      }
      options.failure = '';
      if (failure !== 'locked') await main.getByRole('button', { name: 'Réessayer' }).tap();
      await expect(here(page)).toBeVisible();
    });

  test('a reading asked for by hand ends with the one that takes its place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    let last: Reading | undefined;
    const rig = await open(page, (board) => void (last = board), true, true, { now });
    const here = await machine(page, 'atelier');
    const lost = rig.holdRequest('snapshot');
    await here.getByRole('button', { name: 'Lire à nouveau' }).click();
    await expect(here.locator('button[data-waiting]')).toHaveAccessibleName('Lecture…');
    await expect.poll(lost.waiting).toBe(true);
    /** The phone has its link back: what was being read never comes, and nothing has changed since. */
    const next = rig.holdRequest('snapshot');
    await page.evaluate(() => void dispatchEvent(new Event('online')));
    await expect.poll(next.waiting).toBe(true);
    next.release(last);
    await expect(here.locator('button[data-waiting]')).toHaveCount(0);
    /** It fails once the good reading is there: that one stays. */
    const read = await page.evaluate(() => performance.getEntriesByName('snapshot').length);
    lost.release('offline');
    await heard(page, 'snapshot', read + 1);
    await expect(here.getByText('Fleet répond.', { exact: true })).toBeVisible();
    await visit(page, 'Aujourd’hui');
    await expect(source(page)).toHaveAccessibleName(/^Machine : atelier, (?!hors connexion)/);
  });

  test('back from sleep, Fleet reads again at once and says how old the rest is', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await pocket(page);
    let last: Reading | undefined;
    const rig = await open(page, (board) => void (last = board), true, true, { now });
    const late = page.locator('[data-part=late]');
    /** The sleep cuts the link: what was being read never comes. */
    const lost = rig.holdRequest('snapshot');
    await page.clock.runFor(6_000);
    await expect.poll(lost.waiting).toBe(true);
    await hide(page, true);
    await page.clock.fastForward(3_600_000);
    expect(lost.calls()).toBe(1);

    const next = rig.holdRequest('snapshot');
    await hide(page, false);
    await expect.poll(next.waiting).toBe(true);
    await page.clock.runFor(400);
    await expect(late).toHaveText(/^Relevé .+\. Nouvelle lecture en cours…$/);
    await expect(late).toBeInViewport();
    next.release(last);
    await expect(late).toBeEmpty();
    lost.release('offline');
    await page.clock.runFor(400);
    await today(page).click();
    await expect(source(page)).toHaveAccessibleName(/^Machine : atelier, (?!hors connexion)/);
    /** The page goes back in the history a moment after the day is chosen: that would end a reload. */
    await expect.poll(() => page.evaluate(() => history.state)).toBeNull();

    const first = rig.holdRequest('snapshot');
    await page.reload();
    await expect.poll(first.waiting).toBe(true);
    await hide(page, true);
    await page.clock.fastForward(3_600_000);
    await hide(page, false);
    await expect.poll(first.calls).toBe(2);
    await page.clock.runFor(400);
    /** Nothing was read yet: there is no hour to say. */
    await expect(late).toBeEmpty();
  });

  for (const [what, [request, show]] of Object.entries(readings))
    test(`put away, a phone stops reading ${what}, and reads it again as soon as it is back`, { tag: '@flow' }, async ({ page }) => {
      await page.clock.install({ time: now });
      await pocket(page);
      const rig = await show(page);
      const calls = journal(rig.chat);
      const read = () => calls.filter((call) => request in call).length;
      await page.clock.runFor(21_000);
      await expect.poll(read).toBeGreaterThan(0);
      await hide(page, true);
      /** The next reading was planned already. It is the last one. */
      await page.clock.runFor(21_000);
      const before = read();
      await page.clock.runFor(60_000);
      expect(read()).toBe(before);

      await hide(page, false);
      await expect.poll(read).toBeGreaterThan(before);
      /** The sleep cuts the link: what was being read never comes. */
      const lost = rig.holdRequest(request);
      await page.clock.runFor(21_000);
      await expect.poll(lost.waiting).toBe(true);
      const cut = lost.calls();
      await hide(page, true);
      await hide(page, false);
      await expect.poll(lost.calls).toBeGreaterThan(cut);
    });

  for (const [held, viewport] of [['upright', small.viewport], ['sideways', { width: 780, height: 360 }]] as const)
    test(`held ${held}, the lines of a change slide under the finger and the page stays`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(viewport);
      const pull = pulls();
      pull.first.files[0] = changed('src/rates.ts', { patch: '@@ -1,2 +1,2 @@\n const day = today();\n-old\n+' + 'new '.repeat(60) });
      await day(page, pull);
      await find(page, 'Iris');
      await expect(name(page)).toHaveText('Iris');
      const lines = beside(page).getByRole('group', { name: 'Changements de src/rates.ts' });
      await beside(page).locator('summary', { hasText: 'rates.ts' }).tap();
      await lines.scrollIntoViewIfNeeded();
      await expect(lines, 'they fade where they go on').toHaveAttribute('data-after');
      const number = lines.locator('[data-part=number]').last();
      const hand = await finger(page);
      const slid = () => lines.evaluate((el) => el.scrollLeft);
      /** The fold that was just opened can still move its lines: the finger goes again to where they are. */
      await expect(async () => {
        await lines.evaluate((el) => (el.scrollLeft = 0));
        const { x, y } = (await number.boundingBox())!;
        /** On its own clock: on a busy machine, uneven times throw the lines back to their start once it lifts. */
        await hand.down({ x: 300, y: y + 10 });
        await hand.by(0, 4, -140);
        await hand.up();
        await expect.poll(slid, { timeout: 1000 }).toBeGreaterThan(80);
        const now = (await number.boundingBox())!;
        expect([now.x, now.y], 'its number stays').toEqual([x, y]);
      }).toPass({ timeout: 10_000 });
      const wide = await page.evaluate(() =>
        [...document.querySelectorAll('html, body, body *')].filter((el) => !el.closest('pre') && el.scrollLeft).map((el) => el.outerHTML.slice(0, 80)),
      );
      expect(wide, 'nothing else slides').toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(viewport.width);
      /** What the finger threw can still slide, and take the place that is given here. */
      await expect(async () => {
        await lines.evaluate((el) => (el.scrollLeft = el.scrollWidth));
        await expect(lines, 'their end is there').not.toHaveAttribute('data-after', { timeout: 500 });
      }).toPass({ timeout: 10_000 });
    });

  test('back on its network, a phone reads again without waiting for a lost answer', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await pocket(page);
    const rig = await orders(page);
    /** Their answers never come. */
    const lost = ['orders', 'snapshot'].map((name) => rig.holdRequest(name));
    await page.clock.runFor(21_000);
    await expect.poll(() => lost.map(({ calls }) => calls())).toEqual([1, 1]);
    await page.evaluate(() => void window.dispatchEvent(new Event('online')));
    await expect.poll(() => lost.map(({ calls }) => calls())).toEqual([2, 2]);
    /** The last reading was a moment ago: nothing on screen is old. */
    await expect(page.locator('[data-part=late]')).toBeEmpty();
  });
});

test.describe('a computer', () => {
  test('has nothing of the phone', { tag: '@flow' }, async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    const calls = journal(chat);
    const past = () => page.evaluate(() => [history.length, history.state]);
    const before = await past();
    await expect(source(page)).toHaveAccessibleName(/^Machine : Ce poste, /);
    const tools = await menu(page);
    await expect(tools.getByRole('menuitem', { name: 'Raccourcis' })).toBeVisible();
    await expect(tools.getByRole('menuitem', { name: 'Oublier cet ordinateur' })).toHaveCount(0);
    await page.keyboard.press('Escape');
    await page.keyboard.press('f');
    await page.keyboard.press('Control+k');
    await expect(page.getByRole('dialog').getByText('Entrée')).toBeVisible();
    await page.keyboard.press('Escape');
    await visit(page, 'Aujourd’hui');
    expect(await past()).toEqual(before);

    await field(page).fill('Relance la CI');
    await field(page).press('Enter');
    await expect.poll(() => calls.flatMap((call) => call.message?.message ?? [])).toEqual(['Relance la CI']);
  });

  for (const [width, send, search, writes] of [
    [1280, [32, 32], [[120, 160], 32], ['16px', 39]],
    [360, [44, 44], [[44, 44], 44], ['16px', 35]],
  ] as const)
    test(`keeps the size of its controls and texts, ${width} px`, { tag: '@component' }, async ({ page }) => {
      await page.setViewportSize({ width, height: 820 });
      await open(page, undefined, true, true);
      const size = async (part: Locator) => {
        const box = (await part.boundingBox())!;
        return [Math.round(box.width), Math.round(box.height)];
      };
      expect(await size(page.getByRole('button', { name: 'Envoyer', exact: true }))).toEqual(send);
      /** A finger gets 44 px of it, in a window of any width. */
      expect((await size(request(page).locator('summary')))[1]).toBe(36);
      expect([await field(page).evaluate((el) => getComputedStyle(el).fontSize), (await size(field(page)))[1]]).toEqual(writes);
      await expect(page.locator('#app')).toHaveCSS('padding', '0px');
      /** A narrow window has its tools in the head of the day. */
      if (width === 360) await visit(page, 'Aujourd’hui');
      const [wide, high] = await size(page.getByRole('button', { name: 'Chercher', exact: true }));
      /** Its words are beside its sign, and its key is the one of each system. */
      const [[least, most], tall] = search;
      expect(high).toBe(tall);
      expect(wide).toBeGreaterThanOrEqual(least);
      expect(wide).toBeLessThanOrEqual(most);
    });
});

test.describe('two vibrations', () => {
  test.use(small);

  /** Dispatches a DOM touch event without CDP so the same gesture runs in Chromium and WebKit. */
  async function sendTouch(part: Locator, type: 'touchstart' | 'touchmove' | 'touchend', x: number, y: number) {
    await part.evaluate(
      (el, { type, x, y }) => {
        const point = { identifier: 1, target: el, clientX: x, clientY: y, pageX: x, pageY: y, screenX: x, screenY: y };
        const active = type === 'touchend' ? [] : [point];
        const event = new Event(type, { bubbles: true, cancelable: true });
        Object.defineProperties(event, {
          touches: { value: active },
          targetTouches: { value: active },
          changedTouches: { value: [point] },
        });
        el.dispatchEvent(event);
      },
      { type, x, y },
    );
  }

  test('a long press that took vibrates once, and a short press or drag does not', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const { vibrations } = await pocket(page);
    await day(page, { ...morning(), today: true });
    const row = page.getByRole('region', { name: 'Aujourd’hui', exact: true }).locator('[data-item]').first();
    await expect(row).toBeVisible();
    const box = (await row.boundingBox())!;
    const [x, y] = [box.x + 60, box.y + 12];

    // Short tap (< 450 ms): no menu, no vibration.
    await sendTouch(row, 'touchstart', x, y);
    await page.clock.runFor(200);
    await sendTouch(row, 'touchend', x, y);
    await page.clock.runFor(400);
    await expect(page.getByRole('menu')).toHaveCount(0);
    expect(vibrations).toEqual([]);

    // Drag (> 8 px): cancels hold, no menu, no vibration.
    await sendTouch(row, 'touchstart', x, y);
    await page.clock.runFor(100);
    await sendTouch(row, 'touchmove', x, y + 24);
    await page.clock.runFor(500);
    await sendTouch(row, 'touchend', x, y + 24);
    await expect(page.getByRole('menu')).toHaveCount(0);
    expect(vibrations).toEqual([]);

    // Long press (450 ms without moving): menu opens and vibrates once.
    await sendTouch(row, 'touchstart', x, y);
    await page.clock.runFor(450);
    await expect(page.getByRole('menu')).toBeVisible();
    await sendTouch(row, 'touchend', x, y);
    await expect.poll(() => vibrations).toEqual(['long_press']);
  });

  test('an answer received vibrates once, never on failure and never twice', { tag: '@flow' }, async ({ page }) => {
    const { vibrations } = await pocket(page);
    const rig = await day(page, {
      ...morning(),
      asks: [
        { ...cause, minutes: 45 },
        { ...placeAsk, minutes: 44 },
      ],
      today: true,
    });
    const card = page.locator('[data-part=ask-decision]');
    const send = card.locator('[data-part=request-acts]').getByRole('button').first();

    // Canceled fingerprint: no vibration.
    await card.getByRole('radio').first().check();
    await awake(page);
    const canceled = rig.holdRequest('answer');
    await send.click();
    await expect.poll(canceled.waiting).toBe(true);
    canceled.release('canceled');
    await expect(card).toContainText('Empreinte annulée');
    expect(vibrations).toEqual([]);

    // Refused by daemon: no vibration.
    const rejected = rig.holdRequest('answer');
    await send.click();
    await expect.poll(rejected.waiting).toBe(true);
    rejected.release('rejected');
    await expect(card).toContainText('Envoi refusé');
    expect(vibrations).toEqual([]);

    // Committed: vibrates once, never twice even if tapped again while sending.
    const held = rig.holdRequest('answer');
    await send.click();
    await expect.poll(held.waiting).toBe(true);
    await send.click({ force: true });
    held.pass();
    await expect(card.getByRole('heading', { level: 2 })).toHaveText('On met les filtres au-dessus de la liste, ou à gauche ?');
    await expect.poll(() => vibrations).toEqual(['confirm']);

    // Conflict on the next question: no vibration.
    await awake(page);
    const { handle } = rig.chat.decisions;
    rig.chat.decisions.handle = (q) => {
      if (!q.answer) return handle(q);
      const current = handle({ decision: { epoch: 'test', id: q.answer.id } });
      return typeof current === 'object' && 'questions' in current ? { ...current, state: 'conflict' as const, revision: `${current.revision}-2` } : current;
    };
    await card.getByRole('radio').first().check();
    await expect(async () => {
      await send.click();
      await expect(card).toContainText('Ta réponse n’est pas partie', { timeout: 500 });
    }).toPass();
    expect(vibrations).toEqual(['confirm']);
  });

  test('several linked questions vibrate once when Fleet receives them all', { tag: '@flow' }, async ({ page }) => {
    const { vibrations } = await pocket(page);
    const rig = await open(page, undefined, true, true);
    const card = page.locator('[data-part=ask-decision]');
    await card.getByRole('radio').first().check();
    await card.getByRole('button', { name: 'Continuer' }).tap();
    await card.getByRole('textbox').fill('Infobulle');
    await card.getByRole('button', { name: 'Continuer' }).tap();
    await card.getByRole('checkbox').first().check();
    await card.getByRole('button', { name: 'Relire', exact: true }).tap();
    expect(vibrations).toEqual([]);
    await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).tap();
    await expect(card).toContainText('Réponse remise');
    expect(rig.chat.decisions.calls).toHaveLength(1);
    await expect.poll(() => vibrations).toEqual(['confirm']);
  });

  test('an agreement vibrates once when Fleet accepts it, and stays quiet when refused or stale', { tag: '@flow' }, async ({ page }) => {
    const { vibrations } = await pocket(page);
    const rig = await open(page, undefined, true, true, {
      now,
      eligible: false,
      prepare: ({ queue }) => {
        queue.enabled = true;
        queue.items = entries('proposal', 3, now, 'p');
        const base = {
          agent: 'ops',
          project: 'portail',
          tool: 'github.comment',
          summary: 'Répondre à la review',
          args: { body: 'Vu' },
          preconditions: [],
          status: 'pending' as const,
          createdAt: new Date(now - 60_000).toISOString(),
          expiresAt: new Date(now + 3_600_000).toISOString(),
        };
        queue.proposals = { p0: { ...base, id: 'p0' }, p1: { ...base, id: 'p1' }, p2: { ...base, id: 'p2' } };
      },
    });
    await find(page, 'Toutes les demandes');
    const list = page.getByRole('dialog', { name: 'Toutes les demandes' });

    // Refused by daemon on p0: alertdialog stays open with the reason, no vibration.
    await list.locator('[data-reference]').first().tap();
    await list.getByRole('radio', { name: /Approuver/ }).check();
    const refused = rig.holdRequest('proposal');
    await list.getByRole('button', { name: 'Approuver…' }).tap();
    await confirm(page, 'Approuver');
    await expect.poll(refused.waiting).toBe(true);
    refused.release('rejected');
    await expect(page.getByRole('alertdialog')).toContainText('Fleet refuse de l’appliquer');
    expect(vibrations).toEqual([]);

    // Accepted approval on p0 (retry right from the open confirmation): vibrates once.
    await confirm(page, 'Approuver');
    await expect(list.getByText('Proposition approuvée. Son action attend que Fleet l’exécute.')).toBeVisible();
    await expect.poll(() => vibrations).toEqual(['confirm']);

    // Accepted refusal on p1: vibrates once more.
    await list.locator('[data-reference]').first().tap();
    await list.getByRole('radio', { name: /Refuser/ }).check();
    await list.getByRole('combobox', { name: 'Raison' }).selectOption('unneeded');
    await list.getByRole('button', { name: 'Refuser…' }).tap();
    await confirm(page, 'Refuser');
    await expect(list.getByText('Proposition refusée.')).toBeVisible();
    await expect.poll(() => vibrations).toEqual(['confirm', 'confirm']);

    // Proposal on p2 that expires once its approval is on its way: stays quiet.
    await list.locator('[data-reference]').first().tap();
    const approve = list.getByRole('radio', { name: /Approuver/ });
    await expect(approve).toBeVisible();
    await approve.check();
    const expiry = rig.holdRequest('proposal');
    await list.getByRole('button', { name: 'Approuver…' }).tap();
    await confirm(page, 'Approuver');
    await expect.poll(expiry.waiting).toBe(true);
    rig.chat.queue.proposals!.p2.status = 'expired';
    expiry.pass();
    await expect(list.getByText('Cette proposition a expiré. Rien n’a été décidé.')).toBeVisible();
    expect(vibrations).toEqual(['confirm', 'confirm']);
  });

  test('an objection vibrates once when Fleet receives a fix, never when set aside locally or failed', { tag: '@flow' }, async ({ page }) => {
    const { vibrations } = await pocket(page);
    const rig = await readSheet(page, contested());
    const card = sheet(page).locator('[data-part=objection]');
    await expect(card).toBeVisible();

    // Setting aside is local only: Fleet receives nothing, no vibration.
    await card.getByRole('button', { name: /Écarter l’objection et pouvoir fusionner/ }).tap();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Écarter l’objection', exact: true }).tap();
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Objection tranchée');
    expect(vibrations).toEqual([]);
    await card.getByRole('button', { name: 'Revenir dessus' }).tap();

    // Faire corriger failed: no vibration.
    await card.getByRole('button', { name: /Faire corriger dans une autre version/ }).click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    const failFix = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: /^Envoyer à / }).click();
    await expect.poll(failFix.waiting).toBe(true);
    failFix.release('offline');
    await expect(card).toContainText('Pas parti');
    expect(vibrations).toEqual([]);

    // Faire corriger received: vibrates once.
    await card.getByRole('button', { name: /^Envoyer à / }).click();
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Objection tranchée');
    await expect.poll(() => vibrations).toEqual(['confirm']);
  });

  test('an objection vibrates once when Fleet receives another review, never on failure', { tag: '@flow' }, async ({ page }) => {
    const { vibrations } = await pocket(page);
    const rig = await readSheet(page, contested());
    const card = sheet(page).locator('[data-part=objection]');
    await expect(card).toBeVisible();

    await card.getByRole('button', { name: /Faire vérifier par un autre modèle/ }).click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    const failRetry = rig.holdRequest('order');
    await card.getByRole('button', { name: 'Faire vérifier', exact: true }).click();
    await expect.poll(failRetry.waiting).toBe(true);
    failRetry.release('offline');
    await expect(card).toContainText('Pas parti');
    expect(vibrations).toEqual([]);

    await card.getByRole('button', { name: 'Faire vérifier', exact: true }).click();
    await expect.poll(() => vibrations).toEqual(['confirm']);
  });

  test('an answer opened from the call card vibrates once when received', { tag: '@flow' }, async ({ page }) => {
    const { vibrations } = await pocket(page);
    const asks: NonNullable<Parameters<typeof day>[1]['asks']> = [];
    const rig = await day(page, { ...morning(), asks, today: true });
    // Take Nora (working) in hand, then move to Iris so Nora calls from elsewhere when her question arrives.
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await today(page).tap();
    await find(page, 'Iris');
    await expect(name(page)).toHaveText('Iris');
    asks.push(placeAsk);
    await poll(page);
    const openCall = call(page).locator('[data-part=call-open]');
    await expect(openCall).toBeVisible();
    const card = page.locator('[data-part=ask-decision]');
    /** A press too soon after the card has come falls, and one that opens the question takes the card away. */
    await expect(async () => {
      if (!(await card.isVisible())) await openCall.click({ timeout: 500 });
      await expect(card).toBeVisible({ timeout: 500 });
    }).toPass();
    // Opening the call card itself does not vibrate.
    expect(vibrations).toEqual([]);

    await card.getByRole('radio').first().check();
    await awake(page);
    await card.locator('[data-part=request-acts]').getByRole('button').first().click();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    await expect.poll(() => vibrations).toEqual(['confirm']);
  });

  test('an answer kept by an earlier window never vibrates when its receipt arrives', { tag: '@flow' }, async ({ page }) => {
    const { vibrations } = await pocket(page);
    let recovered = false;
    await open(page, undefined, true, true, {
      prepare(chat) {
        const { handle } = chat.decisions;
        chat.decisions.handle = (q) => {
          if (q.decision && 'operation' in q.decision && q.decision.operation === 'op-earlier') {
            recovered = true;
            return {
              version: 1,
              state: 'committed' as const,
              id: 'd1',
              operation: 'op-earlier',
              committed: new Date(now).toISOString(),
              recipients: [{ thread: 't1', label: 'Nora', state: 'delivered' as const }],
            };
          }
          return handle(q);
        };
      },
    });
    // Draft once so the exact scoped draft key exists, then mark it as pending from an earlier window.
    await page.locator('[data-part=ask-decision]').getByRole('radio').first().check();
    await page.evaluate(() => {
      const key = Object.keys(localStorage).find((k) => k.includes(':decision:') && k.endsWith(':draft'))!;
      localStorage.setItem(key.replace(/:draft$/, ':pending'), 'op-earlier');
    });
    await page.reload();
    await expect.poll(() => recovered).toBe(true);
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((k) => k.endsWith(':pending')))).toEqual([]);
    expect(vibrations).toEqual([]);
  });

  test('a desk, an older app without vibrate, and ordinary messages stay quiet with no error', { tag: '@flow' }, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (err) => errors.push(err.message));
    page.on('console', (msg) => {
      if (msg.type() === 'error') errors.push(msg.text());
    });

    // Older Android app without phone_vibrate: answering works with zero errors.
    await pocket(page, {
      phone_vibrate: () => {
        throw 'Command phone_vibrate not found';
      },
    });
    const rig = await day(page, { ...morning(), asks: [cause], today: true });
    const card = page.locator('[data-part=ask-decision]');
    await card.getByRole('radio').first().check();
    await awake(page);
    await card.locator('[data-part=request-acts]').getByRole('button').first().tap();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    expect(errors).toEqual([]);

    // Ordinary message to the Chief on a phone: no vibration.
    await field(page).fill('Bonjour');
    await page.getByRole('button', { name: 'Envoyer', exact: true }).tap();
    await expect(page.locator('main')).toContainText('Bonjour');
    expect(errors).toEqual([]);
  });

  test('a computer never calls phone_vibrate when answering', { tag: '@flow' }, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (err) => errors.push(err.message));
    page.on('console', (msg) => {
      if (msg.type() === 'error') errors.push(msg.text());
    });
    await page.setViewportSize({ width: 1280, height: 820 });
    const rig = await day(page, { ...morning(), asks: [cause], today: true });
    const card = page.locator('[data-part=ask-decision]');
    await card.getByRole('radio').first().check();
    await awake(page);
    await card.locator('[data-part=request-acts]').getByRole('button').first().tap();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    expect(errors).toEqual([]);
  });
});
