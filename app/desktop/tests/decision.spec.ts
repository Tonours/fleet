import { expect, test, type Page } from '@playwright/test';
import type { Detail, Prompt } from '../src/decisions';
import { draftChoices, journal, open, reviewChoices, secondClick } from './rig';

const decision = (page: Page) => page.getByRole('dialog', { name: 'Décision' });
const reply = (page: Page) => page.locator('[data-action=decide]');
const storage = (page: Page) => page.evaluate(() => JSON.stringify(Object.entries(localStorage).sort()));

test('T28 · a loaded decision stays editable offline', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const calls = journal(rig.chat);
  const dialog = decision(page);
  await reply(page).click();
  await expect(dialog.getByText(/1\/3/)).toBeVisible();

  rig.state.offline = true;
  await expect(dialog.getByText('Hors connexion · Envoi suspendu')).toBeVisible({ timeout: 8000 });
  await dialog.getByRole('radio', { name: /Griser/ }).check();
  await dialog.getByRole('textbox').fill('Même présentation');
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  await dialog.getByRole('textbox').fill('Infobulle');
  await dialog.getByRole('button', { name: 'Retour' }).click();
  await expect(dialog.getByRole('textbox')).toHaveValue('Même présentation');
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  await dialog.getByRole('checkbox', { name: 'Contacts' }).check();
  await dialog.getByText('Relire', { exact: true }).click();
  const send = dialog.getByRole('button', { name: 'Envoyer les 3 réponses' });
  await expect(send).toHaveAttribute('aria-disabled', 'true');
  await send.click({ force: true });
  expect(await storage(page)).toContain('Infobulle');

  rig.state.offline = false;
  await expect(send).toHaveAttribute('aria-disabled', 'false', { timeout: 15000 });
  await expect(dialog.getByText('Infobulle')).toBeVisible();
  expect(calls.filter((q) => q.answer)).toEqual([]);
});

for (const change of ['none', 'replace'] as const)
  test(
    `T28 · a decision opened offline only shows its draft, then ${change}`,
    { tag: '@flow' },
    async ({ page }) => {
      const rig = await open(page, undefined, true, true);
      const calls = journal(rig.chat);
      const dialog = decision(page);
      await draftChoices(page);
      await dialog.getByRole('button', { name: 'Plus tard' }).click();
      rig.state.offline = true;
      await rig.refresh();
      const before = await storage(page);
      const reads = calls.length;

      await reply(page).click();
      await expect(dialog.getByRole('status')).toHaveText(
        'Hors connexion · Les questions seront chargées à la reconnexion',
      );
      const saved = dialog.locator('[data-part=saved]');
      await expect(saved).toContainText('Brouillon enregistré · à vérifier à la reconnexion');
      await expect(saved).toContainText('Même présentation');
      await expect(saved).toContainText('Infobulle');
      await expect(saved).toContainText('Sans réponse');
      await expect(dialog.locator('input, textarea')).toHaveCount(0);
      await expect(dialog.getByText('Envoi suspendu')).toHaveCount(0);
      expect(await storage(page)).toBe(before);
      expect(calls).toHaveLength(reads);

      // The normal reading resumes by itself and keeps the choices.
      rig.chat.decisions.flags.change = change;
      rig.state.offline = false;
      if (change === 'replace') {
        await expect(dialog.getByText(/La décision a changé/)).toBeVisible({ timeout: 15000 });
        await dialog.getByRole('button', { name: 'Ouvrir la version actuelle' }).click();
        await expect(dialog.getByText(/Ancienne saisie · Griser/)).toBeAttached();
      } else {
        await dialog.getByRole('button', { name: 'Retour' }).click();
        await expect(dialog.getByRole('textbox')).toHaveValue('Infobulle');
      }
      expect(calls.filter((q) => q.answer)).toEqual([]);
    },
  );

for (const [name, value] of [
  ['absent', null],
  ['unreadable', '{"detail":{"questions":[{"id":"x"}]}}'],
  [
    'oddly typed',
    JSON.stringify({
      detail: { questions: [{ id: 'q0', text: { fr: 'On grise ?' }, mode: 'single', options: [] }] },
      answers: [{ id: 'q0', keys: [], text: 'Oui' }],
      step: 0,
    }),
  ],
] as const)
  test(`T28 · an ${name} draft is never written offline`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const dialog = decision(page);
    await reply(page).click();
    await expect(dialog.getByText(/1\/3/)).toBeVisible();
    await dialog.getByRole('button', { name: 'Plus tard' }).click();
    await page.evaluate((text) => {
      for (const key of Object.keys(localStorage))
        if (key.endsWith(':draft')) {
          if (text) localStorage.setItem(key, text);
          else localStorage.removeItem(key);
        }
    }, value);
    rig.state.offline = true;
    await rig.refresh();
    const before = await storage(page);
    await reply(page).click();
    await expect(dialog.getByRole('status')).toContainText('Les questions seront chargées');
    await expect(dialog.locator('[data-part=saved], input, textarea')).toHaveCount(0);
    expect(await storage(page)).toBe(before);
    if (!value) return;
    // Back online it is still neither shown nor replaced.
    rig.state.offline = false;
    await expect(dialog.getByText(/Ton brouillon est conservé/)).toBeVisible({ timeout: 15000 });
    expect(await storage(page)).toBe(before);
  });

test('T28 · a pending answer is announced offline, not checked', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const dialog = decision(page);
  await reply(page).click();
  await expect(dialog.getByText(/1\/3/)).toBeVisible();
  await dialog.getByRole('button', { name: 'Plus tard' }).click();
  await page.evaluate(() => {
    const key = Object.keys(localStorage).find((k) => k.endsWith(':draft'))!;
    localStorage.setItem(key.replace(/:draft$/, ':pending'), '1-2-3-4');
  });
  rig.state.offline = true;
  await rig.refresh();
  const calls = journal(rig.chat);
  await reply(page).click();
  await expect(dialog.getByRole('status')).toHaveText('Hors connexion · Envoi à vérifier à la reconnexion');
  await expect(dialog.getByText('Vérification de l’envoi…')).toHaveCount(0);
  expect(calls).toEqual([]);
});

type Chat = Awaited<ReturnType<typeof open>>['chat'];

/** Change what the daemon answers when the decision is read. */
function rewrite(chat: Chat, change: (detail: Detail) => void) {
  const original = chat.handle;
  chat.handle = (q) => {
    const reply = original(q);
    if (!q.decision || !('id' in q.decision) || !reply || typeof reply !== 'object') return reply;
    const detail = structuredClone(reply) as unknown as Detail;
    change(detail);
    return detail as unknown as typeof reply;
  };
}

const footer = (page: Page) => decision(page).getByRole('button', { name: /^(Continuer|Relire|Envoyer.*)$/ });

for (const [width, height] of [
  [900, 720],
  [360, 520],
] as const)
  test(`T19 · S1 · only the body scrolls at ${width} px`, { tag: '@component' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await open(page, undefined, true, true);
    rewrite(rig.chat, (d) => {
      for (const q of d.questions) q.comparison = 'Une ligne de comparaison.\n'.repeat(40);
    });
    const dialog = decision(page);
    await reply(page).click();
    const frame = () =>
      dialog.evaluate((el) => {
        const body = [...el.children].find((c) => getComputedStyle(c).overflowY === 'auto')!;
        const box = (c: Element) => [c.getBoundingClientRect().top, c.getBoundingClientRect().bottom];
        return {
          still: [box(el), box(el.firstElementChild!), box(el.lastElementChild!)],
          popup: el.scrollTop,
          body: body.scrollTop,
          inside: el.getBoundingClientRect().bottom <= innerHeight && el.getBoundingClientRect().top >= 0,
        };
      });
    const step = async (count: string) => {
      await expect(dialog.getByText(count)).toBeVisible();
      const top = await frame();
      expect(top).toMatchObject({ popup: 0, body: 0, inside: true });
      await dialog.getByText('Comparer les options').click();
      await dialog.getByText('Une ligne de comparaison').hover();
      await page.mouse.wheel(0, 300);
      await expect.poll(async () => (await frame()).body).toBeGreaterThan(100);
      const scrolled = await frame();
      expect(scrolled.still).toEqual(top.still);
      expect(scrolled.popup).toBe(0);
      await expect(footer(page)).toBeInViewport({ ratio: 1 });
      await expect(dialog.getByRole('button', { name: 'Plus tard' })).toBeInViewport({ ratio: 1 });
      return top.still;
    };
    const first = await step('Exporter sans permission · 1/3');
    await dialog.getByRole('radio', { name: /Griser/ }).check();
    await footer(page).click();
    expect(await step('Exporter sans permission · 2/3')).toEqual(first);
    await dialog.getByRole('textbox').fill('Infobulle');
    await footer(page).click();
    expect(await step('Exporter sans permission · 3/3')).toEqual(first);
    await dialog.getByRole('checkbox', { name: 'Contacts' }).check();
    await footer(page).click();
    await expect(dialog.getByText('Exporter sans permission · Relecture')).toBeVisible();
    // A long title may take a second line: the dialog and its footer still keep their place.
    const last = (await frame()).still;
    expect([last[0], last[2]]).toEqual([first[0], first[2]]);
    expect((await frame()).body).toBe(0);
    await footer(page).click();
    await expect(dialog.getByText('Réponses enregistrées')).toBeVisible();
    expect(rig.chat.decisions.calls.map((c) => c.answers)).toEqual([
      [
        { id: 'q0', keys: ['grey'], text: null },
        { id: 'hint', keys: [], text: 'Infobulle' },
        { id: 'screens', keys: ['contacts'], text: null },
      ],
    ]);
  });

test(
  'S1 · the options show the advice, the choice and keep reason and cost',
  { tag: '@component' },
  async ({ page }) => {
    await open(page, undefined, true, true);
    const dialog = decision(page);
    await reply(page).click();
    const option = dialog.locator('[data-part=option]');
    await expect(option.first()).toContainText('Recommandé');
    await expect(option.last()).not.toContainText('Recommandé');
    await expect(
      dialog.getByText('Pourquoi cette recommandation · Contacts et Dossiers font déjà ce choix.'),
    ).toBeVisible();
    await expect(dialog.getByText('Deux agents attendent cette règle.')).toBeVisible();
    await expect(option.locator('svg:visible')).toHaveCount(0);
    await dialog.getByRole('radio', { name: /Masquer/ }).check();
    await expect(option.last().locator('svg')).toBeVisible();
    await expect(option.first().locator('svg')).toBeHidden();
    const look = (i: number) =>
      option.nth(i).evaluate((el) => {
        const s = getComputedStyle(el);
        return { ink: s.color === getComputedStyle(document.body).color, edge: s.borderColor === s.color };
      });
    expect(await look(0)).toEqual({ ink: true, edge: false });
    expect(await look(1)).toEqual({ ink: true, edge: true });

    // A click beside the dialog never closes it.
    await page.mouse.click(3, 300);
    await expect(dialog.getByRole('radio', { name: /Masquer/ })).toBeChecked();
  },
);

test('T20 · every kind of answer keeps its nature and its payload', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const dialog = decision(page);
  const field = (name: string) => dialog.getByRole('textbox', { name, exact: true });
  const next = dialog.getByRole('button', { name: /^(Continuer|Relire)$/ });
  const only = async (name: string, value: string) => {
    await expect(dialog.getByRole('textbox')).toHaveCount(1);
    await expect(field(name)).toHaveValue(value);
  };
  await reply(page).click();

  // A single choice without an option: the text is the answer, a blank one is not.
  await only('Autre réponse', '');
  await field('Autre réponse').fill('   ');
  await expect(next).toBeDisabled();
  await field('Autre réponse').fill('Selon le rôle');
  await expect(next).toBeEnabled();
  await dialog.getByRole('radio', { name: /Griser/ }).check();
  await only('Précision (facultative)', 'Selon le rôle');
  await dialog.getByRole('radio', { name: /Masquer/ }).check();
  await only('Précision (facultative)', 'Selon le rôle');

  // Another answer drops the option, keeps the text and puts the cursor in it.
  await dialog.getByRole('button', { name: 'Répondre autrement' }).click();
  await only('Autre réponse', 'Selon le rôle');
  await expect(field('Autre réponse')).toBeFocused();
  await expect(dialog.getByRole('radio', { checked: true })).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'Répondre autrement' })).toHaveCount(0);

  // A text question, then back and forth, closed and opened again.
  await next.click();
  await only('Ta réponse', '');
  await expect(next).toBeDisabled();
  await field('Ta réponse').fill('Infobulle\navec un lien');
  await dialog.getByRole('button', { name: 'Retour' }).click();
  await only('Autre réponse', 'Selon le rôle');
  await dialog.getByRole('button', { name: 'Plus tard' }).click();
  await reply(page).click();
  await only('Autre réponse', 'Selon le rôle');
  await next.click();
  await only('Ta réponse', 'Infobulle\navec un lien');
  await next.click();

  // Several choices: the text alone is never enough, the order is the one of the clicks.
  await field('Précision (facultative)').fill('  ');
  await expect(next).toBeDisabled();
  await field('Précision (facultative)').fill('Sauf les archives');
  await expect(next).toBeDisabled();
  await dialog.getByRole('checkbox', { name: 'Dossiers' }).check();
  await expect(dialog.getByText('Choisis entre 1 et 2 options · 1 choisie')).toBeVisible();
  await dialog.getByRole('checkbox', { name: 'Contacts' }).check();
  await next.click();

  // The review names every text.
  const natures = dialog.locator('section small');
  await expect(natures).toHaveText(['Autre réponse', 'Ta réponse', 'Précision']);
  await dialog.getByRole('button', { name: 'Modifier la réponse 3' }).click();
  await field('Précision (facultative)').fill('   ');
  await next.click();
  await expect(natures).toHaveText(['Autre réponse', 'Ta réponse']);
  await footer(page).dblclick();
  await expect(dialog.getByText('Réponses enregistrées')).toBeVisible();
  expect(rig.chat.decisions.calls.map((c) => c.answers)).toEqual([
    [
      { id: 'q0', keys: [], text: 'Selon le rôle' },
      { id: 'hint', keys: [], text: 'Infobulle\navec un lien' },
      { id: 'screens', keys: ['files', 'contacts'], text: null },
    ],
  ]);
});

test('T21 · S2 · a conflict is told question by question', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const dialog = decision(page);
  await reviewChoices(page);
  const added: Prompt = {
    id: 'added',
    text: 'Faut-il prévenir les équipes ?',
    seen: 'v9',
    opened: 0,
    status: 'open',
    asker: 'API',
    thread: 't1',
    mode: 'text',
    options: [],
  };
  // Another order, so that a comparison by position is wrong everywhere.
  rewrite(rig.chat, (d) => {
    const [export_, hint, screens] = d.questions;
    d.state = 'conflict';
    d.revision = 'rev-2';
    d.questions = [
      added,
      { ...screens, max: 1, seen: 'v8' },
      { ...export_, status: 'answered', by: 'Léa', answer: { key: 'hide', at: '2026-09-27T09:12:00Z' } },
    ];
    expect(hint.id).toBe('hint');
  });
  await expect(dialog.getByRole('heading', { name: 'Envoi suspendu' })).toBeVisible({ timeout: 15000 });
  const rows = dialog.locator('[data-part=change]');
  await expect(rows).toHaveCount(4);
  await expect(rows.nth(0)).toHaveText('AjoutéeFaut-il prévenir les équipes ?');
  await expect(rows.nth(1)).toContainText('Modifiée');
  await expect(rows.nth(1).locator('div', { hasText: 'Avant' })).toContainText('Entre 1 et 2 options');
  await expect(rows.nth(1).locator('div', { hasText: 'Maintenant' })).toContainText('Entre 1 et 1 options');
  await expect(rows.nth(1)).toContainText('Ancienne saisie · Contacts');
  await expect(rows.nth(2)).toContainText('Répondue ailleurs');
  await expect(rows.nth(2)).toContainText('Réponse enregistrée · Léa · Masquer le bouton');
  await expect(rows.nth(2)).toContainText('Ancienne saisie · Griser le bouton Exporter');
  await expect(rows.nth(3)).toContainText('Retirée');
  await expect(rows.nth(3)).toContainText('Comment expliquer la restriction ?');
  await expect(rows.nth(3)).toContainText('Ancienne saisie · Infobulle');
  await expect(dialog.getByRole('button', { name: /Envoyer/ })).toHaveCount(0);
  expect(rig.chat.decisions.calls).toEqual([]);
});

for (const [name, change] of Object.entries<(q: Prompt) => void>({
  text: (q) => (q.text += ' (bis)'),
  options: (q) => (q.options[1].label = 'Retirer le bouton'),
  recommendation: (q) => (q.recommended = 'hide'),
  mode: (q) => Object.assign(q, { mode: 'multiple', min: 1, max: 2 }),
  nothing: () => undefined,
}))
  test(`T21 · a question with a new version of its ${name}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const dialog = decision(page);
    await reviewChoices(page);
    rewrite(rig.chat, (d) => {
      d.state = 'conflict';
      d.revision = 'rev-2';
      change(d.questions[0]);
    });
    const rows = dialog.locator('[data-part=change]');
    await expect(rows.first()).toContainText(name === 'nothing' ? 'Inchangée' : 'Modifiée', {
      timeout: 15000,
    });
    await expect(rows.filter({ hasText: 'Inchangée' })).toHaveCount(name === 'nothing' ? 3 : 2);
  });

test('9A-1 · a double click on `Relire` never sends', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const calls = journal(rig.chat);
  const dialog = await draftChoices(page);
  await dialog.getByRole('checkbox', { name: 'Contacts' }).check();
  await dialog.getByRole('button', { name: 'Relire', exact: true }).dblclick();
  const send = dialog.getByRole('button', { name: 'Envoyer les 3 réponses' });
  await expect(send).toBeVisible();
  await secondClick(page, send);
  await expect(dialog.getByText('Relis tes réponses')).toBeVisible();
  expect(calls.filter((q) => q.answer)).toEqual([]);
  await send.focus();
  await page.keyboard.press('Enter');
  await expect(dialog.getByText('Réponses enregistrées')).toBeVisible();
  expect(calls.filter((q) => q.answer)).toHaveLength(1);
});

// --- G9: what helps to choose stays in view and in ink ------------------------

test('G9 · a chosen option leaves its detail field in view', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, undefined, true, true);
  const dialog = decision(page);
  await reply(page).click();
  await dialog.getByRole('radio', { name: /Griser/ }).check();
  const field = dialog.getByRole('textbox', { name: 'Précision (facultative)' });
  await expect(field).toBeVisible();
  const at = await field.evaluate((el) => {
    let body = el.parentElement!;
    while (getComputedStyle(body).overflowY !== 'auto') body = body.parentElement!;
    const [view, label] = [body, el.closest('label')!].map((x) => x.getBoundingClientRect());
    return { scrolled: body.scrollTop, above: label.top - view.top, below: view.bottom - label.bottom };
  });
  expect(at.scrolled).toBe(0);
  expect(at.above).toBeGreaterThanOrEqual(0);
  expect(at.below).toBeGreaterThanOrEqual(0);
});

test('G9 · F20 · an option keeps its words and the ink of its title', { tag: '@flow' }, async ({ page }) => {
  const long =
    'Griser le bouton Exporter dans tous les écrans où la permission manque, même quand une autre action reste disponible à côté de lui';
  const detailed = 'Masquer le bouton\nLe menu reste plus court';
  const rig = await open(page, undefined, true, true);
  rewrite(rig.chat, (d) => {
    d.questions[0].options = [
      { key: 'grey', label: long },
      { key: 'hide', label: detailed },
      { key: 'ask', label: 'Demander' },
    ];
    d.questions[0].recommended = 'ask';
  });
  const dialog = decision(page);
  await reply(page).click();
  const label = (i: number) =>
    dialog
      .locator('[data-part=option]')
      .nth(i)
      .locator('input + span > span:first-child')
      .evaluate((el) => {
        const probe = document.body.appendChild(document.createElement('i'));
        const paint = (token: string) => {
          probe.style.color = `var(--${token})`;
          return getComputedStyle(probe).color;
        };
        const names = new Map(['foreground', 'muted-foreground'].map((t) => [paint(t), t]));
        probe.remove();
        const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
        const parts: [string, string][] = [];
        while (walk.nextNode()) {
          const { color } = getComputedStyle(walk.currentNode.parentElement!);
          parts.push([walk.currentNode.textContent!, names.get(color) ?? color]);
        }
        const range = document.createRange();
        range.selectNodeContents(el);
        const lines = new Set([...range.getClientRects()].map((r) => Math.round(r.bottom))).size;
        return { text: el.textContent, lines, parts };
      });

  // A long title that wraps is a title on each of its lines.
  const first = await label(0);
  expect(first.text).toBe(long);
  expect(first.lines).toBeGreaterThan(1);
  expect(first.parts).toEqual([[long, 'foreground']]);
  // Only what follows the first line break is a description.
  const second = await label(1);
  expect(second.text).toBe(detailed);
  expect(second.parts).toEqual([
    ['Masquer le bouton', 'foreground'],
    ['\nLe menu reste plus court', 'muted-foreground'],
  ]);

  // The advice stands by the label it is about, without an outline of its own.
  const advised = dialog.locator('[data-part=option]').nth(2);
  const word = (await advised.getByText('Demander', { exact: true }).boundingBox())!;
  const badge = advised.getByText('Recommandé', { exact: true });
  const mark = (await badge.boundingBox())!;
  expect(mark.x - word.x - word.width).toBeGreaterThan(0);
  expect(mark.x - word.x - word.width).toBeLessThanOrEqual(8.5);
  await expect(badge).toHaveCSS('border-top-width', '0px');
  await expect(badge).not.toHaveAttribute('data-tone');

  // Pointing at the chosen option does not make it look less chosen.
  await advised.getByRole('radio').check();
  await page.mouse.move(0, 0);
  const chosen = await advised.evaluate((el) => getComputedStyle(el).backgroundColor);
  await advised.hover();
  await expect(advised).toHaveCSS('background-color', chosen);
});

test('G12 · a narrow dialog shortens its title, not a narrow window', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await reply(page).click();
  const title = decision(page).getByRole('heading', { level: 1 });
  await expect(title).toBeVisible();
  for (const [width, height, root, size, line] of [
    [900, 720, 16, 16, 24],
    [360, 640, 16, 16, 24],
    [420, 720, 32, 28, 40],
  ]) {
    await page.setViewportSize({ width, height });
    await page.evaluate((px) => (document.documentElement.style.fontSize = px + 'px'), root);
    const at = width + ' px · ' + root + ' px';
    await expect.soft(title, at).toHaveCSS('font-size', size + 'px');
    await expect.soft(title, at).toHaveCSS('line-height', line + 'px');
  }
});

for (const reason of ['withdrawn', 'rejected', 'deadline'] as const) {
  test(`a refused send stays explicit after refresh · ${reason}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    let refused = false;
    let reads = 0;
    rewrite(rig.chat, (detail) => {
      if (refused) {
        reads++;
        if (reason === 'withdrawn') {
          Object.assign(detail, { state: 'conflict', questions: [], revision: 'gone' });
          return;
        }
        if (reason === 'deadline') {
          detail.deadline = 1800000000000;
          detail.revision = 'due';
        }
      }
      detail.waiting = ['t0'];
    });
    const dialog = await reviewChoices(page);
    const pending = rig.holdRequest('answer');
    await dialog.getByText('Envoyer les 3 réponses').click();
    await expect.poll(pending.waiting).toBe(true);
    refused = true;
    pending.release(reason === 'rejected' ? 'rejected' : {
      id: 'group', state: 'conflict', revision: 'new', questions: [],
      ...(reason === 'deadline' && { waiting: ['t0'], deadline: 1800000000000 }),
    });
    await expect.poll(() => reads, { timeout: 9000 }).toBeGreaterThan(0);
    const notice = dialog.getByText(/Envoi non effectué|Envoi refusé/);
    await expect(notice).toBeVisible();
    if (reason === 'withdrawn') {
      await expect(dialog.getByText(/plus disponible/)).toBeVisible();
      await expect(notice).toHaveText('Envoi non effectué.');
    } else {
      await expect(notice).toContainText(reason === 'deadline' ? 'Le contexte a changé' : 'Envoi refusé');
      await dialog.getByRole('button', { name: 'Modifier la réponse 1' }).click();
      await expect(notice).toBeVisible();
      await dialog.getByRole('radio', { name: /Masquer/ }).check();
      await expect(notice).toHaveCount(0);
    }
    expect(pending.calls()).toBe(1);
  });
}

test('Return from the dialog keeps the latest wording and precision offline', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { compare: true });
  const desk = page.locator('[data-part=inline-decision]');
  await desk.getByRole('radio').first().check();
  rewrite(rig.chat, detail => {
    detail.revision = 'r2';
    Object.assign(detail.questions[0], { seen: 'v2', text: 'Exporter le registre ?' });
  });
  await reply(page).click();
  const dialog = decision(page);
  await expect(dialog.getByText('Exporter le registre ?', { exact: true }).last()).toBeVisible();
  await dialog.getByRole('radio').nth(1).check();
  await dialog.getByRole('textbox').fill('Limiter aux administrateurs');
  rig.state.offline = true;
  await expect(dialog.getByText('Hors connexion · Envoi suspendu')).toBeVisible({ timeout: 9000 });
  await dialog.getByText('Plus tard').click();
  await expect(desk.getByRole('heading').first()).toHaveText('Exporter le registre ?');
  await expect(desk.getByRole('radio').nth(1)).toBeChecked();
  await expect(desk.getByRole('textbox')).toHaveValue('Limiter aux administrateurs');
  await expect(desk.getByRole('button', { name: /Agrandir/ })).toHaveCount(2);
});

test('Return from a new step keeps the opener at its reading position', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, undefined, true, true, { compare: true });
  await expect(page.getByRole('button', { name: /Agrandir.*Griser/ })).toBeVisible();
  const top = () => reply(page).evaluate(el => el.getBoundingClientRect().top);
  await reply(page).evaluate(el => el.scrollIntoView({ block: 'start' }));
  const before = await top();
  const dialog = await reviewChoices(page);
  await dialog.getByText('Plus tard').click();
  await expect(reply(page)).toBeFocused();
  await expect.poll(async () => Math.abs(await top() - before)).toBeLessThan(1);
});

test('Return after a committed answer never edits the stale question', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const dialog = await reviewChoices(page);
  const handle = rig.chat.handle;
  rig.chat.handle = q => {
    const result = handle(q);
    if (q.answer) rig.state.offline = true;
    return result;
  };
  await dialog.getByText('Envoyer les 3 réponses').click();
  await expect(dialog.getByText('Réponses enregistrées')).toBeVisible();
  await dialog.getByText('Fermer').click();
  await expect(page.locator('[data-part=priority]')).toContainText('Réponses enregistrées');
  await expect(reply(page)).toHaveCount(0);
  await expect(page.locator('[data-part=priority] input')).toHaveCount(0);
  expect(rig.chat.decisions.calls).toHaveLength(1);
});

test('Return after an absent operation never queries that operation again', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const dialog = await reviewChoices(page);
  const pending = rig.holdRequest('answer');
  await dialog.getByText('Envoyer les 3 réponses').click();
  await expect.poll(pending.waiting).toBe(true);
  pending.release('timeout');
  await expect(dialog.getByText(/Réception à vérifier/)).toBeVisible();
  await dialog.getByText('Plus tard').click();
  const calls = journal(rig.chat);
  await page.getByText('Vérifier l’envoi des réponses').click();
  await dialog.getByRole('button', { name: 'Recharger' }).click();
  await expect(dialog.getByText('Relis tes réponses')).toBeVisible();
  await dialog.getByText('Plus tard').click();
  await expect(page.locator('[data-part=inline-decision]')).toContainText('Infobulle');
  expect(calls.filter(q => q.decision && 'operation' in q.decision)).toHaveLength(1);
});

test('Return to the same step shows the precision and lets the owner replace it', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const desk = page.locator('[data-part=inline-decision]');
  await desk.getByRole('radio').first().check();
  await reply(page).click();
  const dialog = decision(page);
  await dialog.getByRole('radio').nth(1).check();
  await dialog.getByRole('textbox').fill('Masquer pour les invités');
  await dialog.getByText('Plus tard').click();
  await expect(desk.getByRole('radio').nth(1)).toBeChecked();
  const text = desk.getByRole('textbox');
  await expect(text).toHaveValue('Masquer pour les invités');
  await text.fill('');
  await expect(text).toBeFocused();
  await page.keyboard.type('Seulement sur mobile');
  await expect(text).toHaveValue('Seulement sur mobile');
});

test('Return from another tab never rolls the offline desk back to a stored draft', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const desk = page.locator('[data-part=inline-decision]');
  await desk.getByRole('radio').first().check();
  rewrite(rig.chat, detail => {
    detail.revision = 'r2';
    Object.assign(detail.questions[0], { seen: 'v2', text: 'Exporter le registre ?' });
  });
  await rig.refresh();
  await expect(desk.locator('[data-part=change]').first()).toContainText('Exporter le registre ?');
  rig.state.offline = true;
  await rig.refresh();
  await page.keyboard.press('3');
  await expect(page.getByRole('main', { name: 'Fleet · Flotte' })).toBeVisible();
  await page.keyboard.press('1');
  await expect(desk).toContainText('Exporter le registre ?');
  await expect(desk.locator('[data-part=change]').first()).toContainText(/Maintenant.*Exporter le registre/);
});

async function twoSubmissions(page: Page, outcome: string) {
  const rig = await open(page, undefined, true, true);
  const dialog = await reviewChoices(page);
  const snapshot = rig.holdRequest('snapshot');
  const projects = page.locator('[data-part=projects]');
  await dialog.getByText('Envoyer les 3 réponses').click();
  await dialog.getByText('Fermer').click();
  await projects.getByRole('button', { name: /raccourcis/ }).click();
  await reply(page).click();
  await dialog.getByRole('textbox').fill('Oui');
  await dialog.getByText('Relire', { exact: true }).click();
  const pending = outcome === 'pending' ? rig.holdRequest('answer') : undefined;
  await dialog.getByText('Envoyer la réponse').click();
  if (pending) {
    await expect.poll(pending.waiting).toBe(true);
    pending.release('timeout');
    await expect(dialog.getByText(/Réception à vérifier/)).toBeVisible();
    await dialog.getByText('Plus tard').click();
  } else await dialog.getByText('Fermer').click();
  await projects.getByRole('button', { name: 'Exporter sans permission' }).click();
  await expect(reply(page)).toHaveCount(0);
  await expect(page.locator('[data-part=priority]')).toContainText('Réponses enregistrées');
  snapshot.release('offline');
  expect(rig.chat.decisions.calls).toHaveLength(pending ? 1 : 2);
}

for (const outcome of ['confirmed', 'pending'])
  test(`Return after a second submission · ${outcome}`, { tag: '@flow' }, ({ page }) => twoSubmissions(page, outcome));

test('Return from a dialog without a reading keeps a known conflict', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const desk = page.locator('[data-part=inline-decision]');
  await desk.getByRole('radio').first().check();
  rewrite(rig.chat, detail => {
    detail.state = 'conflict';
    detail.revision = 'withdrawn';
    detail.questions = [];
  });
  await rig.refresh();
  await expect(desk.getByText('Vérifier la version')).toBeVisible();
  rig.state.offline = true;
  await rig.refresh();
  await desk.getByText('Vérifier la version').click();
  await decision(page).getByText('Plus tard').click();
  await expect(desk.getByText('Vérifier la version')).toBeVisible();
  await expect(desk.getByRole('radio')).toHaveCount(0);
});

test('Return to the first step keeps the opener still after image decoding', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, undefined, true, true, { compare: true });
  const desk = page.locator('[data-part=inline-decision]');
  await desk.getByRole('radio').first().check();
  await desk.getByRole('button', { name: 'Continuer', exact: true }).click();
  await expect(desk.getByRole('textbox')).toBeVisible();
  await reply(page).evaluate(el => el.scrollIntoView({ block: 'center' }));
  const top = () => reply(page).evaluate(el => el.getBoundingClientRect().top);
  const before = await top();
  await reply(page).click();
  await decision(page).getByText('Retour', { exact: true }).click();
  await decision(page).getByText('Plus tard').click();
  await expect(desk.getByRole('button', { name: /Agrandir/ })).toHaveCount(2);
  await expect.poll(async () => Math.abs(await top() - before)).toBeLessThan(1);
});

test('Return after opening a successor keeps the superseded draft locked', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const dialog = await reviewChoices(page);
  const snapshot = rig.holdRequest('snapshot');
  rig.chat.decisions.flags.change = 'replace';
  await dialog.getByText('Envoyer les 3 réponses').click();
  await dialog.getByText('Ouvrir la version actuelle').click();
  await expect(dialog.getByText(/Ancienne saisie · Griser/)).toBeAttached();
  snapshot.release('offline');
  await expect(dialog.getByText('Hors connexion · Envoi suspendu')).toBeVisible();
  await dialog.getByText('Plus tard').click();
  const desk = page.locator('[data-part=inline-decision]');
  await expect(desk.getByText('Vérifier la version')).toBeVisible();
  await expect(desk.getByRole('radio')).toHaveCount(0);
});

test('Return to text options releases the reserved height for a broken preview', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { compare: true });
  const desk = page.locator('[data-part=inline-decision]');
  const zoom = desk.getByRole('button', { name: /Agrandir/ });
  await expect(zoom).toHaveCount(2);
  rig.chat.decisions.item.renders![0].digest = '0'.repeat(64);
  rewrite(rig.chat, detail => { detail.revision = 'r2'; });
  await rig.refresh();
  await expect(zoom).toHaveCount(0);
  await expect.poll(() => desk.getByRole('radiogroup').evaluate(el => el.clientHeight)).toBeLessThan(180);
  await expect(desk.getByRole('radio')).toHaveCount(2);
});

async function lateReading(page: Page, reading: string) {
  const rig = await open(page, undefined, true, true);
  const dialog = await reviewChoices(page);
  const snapshot = rig.holdRequest('snapshot');
  if (reading === 'members') rig.chat.decisions.flags.change = 'withdraw';
  const original = rig.chat.decisions.adapt(rig.snapshot());
  rig.chat.decisions.flags.change = 'replace';
  await dialog.getByText('Envoyer les 3 réponses').click();
  await dialog.getByText('Ouvrir la version actuelle').click();
  const late = rig.chat.decisions.adapt(rig.snapshot());
  await dialog.getByRole('radio').check();
  for (let i = 0; i < 2; i++) await dialog.getByText('Continuer', { exact: true }).click();
  await dialog.getByText('Relire', { exact: true }).click();
  rig.chat.decisions.flags.lost = reading === 'recovery';
  await dialog.getByText('Envoyer les 3 réponses').click();
  if (reading === 'recovery') {
    await expect(dialog.getByText(/Réception à vérifier/)).toBeVisible();
    await dialog.getByText('Plus tard').click();
    await page.getByText('Vérifier l’envoi des réponses').click();
  }
  await expect(dialog.getByText('Réponses enregistrées')).toBeVisible();
  await expect(dialog.getByText('Décision suivante')).toHaveCount(0);
  await dialog.getByText('Fermer').click();
  await expect(reply(page)).toHaveCount(0);
  await expect(page.getByText(/Le relevé n’est pas encore à jour/)).toBeVisible();
  snapshot.release(reading === 'replacement' ? late : reading === 'offline' ? 'offline' : original);
  await expect(page.getByRole('button', { name: 'Actualiser' })).toHaveAttribute('aria-disabled', 'false');
  await expect(page.locator('[data-part=priority]')).toContainText('Réponses enregistrées');
  await expect(reply(page)).toHaveCount(0);
  if (reading === 'members') {
    const projects = page.locator('[data-part=projects]');
    for (const q of original.needsYou.questions.items.slice(0, 2)) {
      await projects.getByRole('button', { name: q.text, exact: true }).click();
      await expect(reply(page)).toHaveCount(0);
    }
    await projects.getByRole('button', { name: /raccourcis/ }).click();
    await expect(reply(page)).toBeVisible();
  }
}

for (const reading of ['original', 'replacement', 'offline', 'recovery', 'members'])
  test(`Return keeps a successor closed · ${reading}`, { tag: '@flow' }, ({ page }) => lateReading(page, reading));
