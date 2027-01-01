import { expect, test, type Page } from '@playwright/test';
import { entries, type QueueItem } from './queue';
import { appWindow, awake, choose, faint, filled, find, headline, journal, open, places, request, reviewChoices, visit } from './rig';
import type { Reading } from '../src/desktop';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const secret = '/Users/owner/clients/secret-path';
const opener = (page: Page) => page.getByRole('button', { name: 'Toutes les demandes' }).first();
const others = (page: Page) => request(page).getByRole('button', { name: /autres$/ });
const view = (page: Page) => page.getByRole('dialog', { name: 'Toutes les demandes' });
const rows = (page: Page) => view(page).locator('[data-reference]');
const more = (page: Page) => view(page).getByRole('button', { name: 'Afficher la suite' });
const reload = (page: Page) => view(page).getByRole('button', { name: 'Recharger la liste' });
const editor = (page: Page) => page.locator('[data-part=ask-decision]');

/** 2 unknown effects, a group of 3, 129 questions and 3 proposals: 135 entries. */
function crowd(): QueueItem[] {
  const questions = entries('question', 130, now, 'n');
  questions[0] = { ...questions[0], ids: ['q0', 'hint', 'screens'], reason: 'deadline', deadline: now - 1 };
  return [...entries('unknown', 2, now, 'u'), ...questions, ...entries('proposal', 3, now, 'p')];
}

async function start(
  page: Page,
  { items = crowd(), adjust }: { items?: QueueItem[]; adjust?: (b: Reading) => void } = {},
) {
  const rig = await open(page, adjust, true, true, {
    now,
    eligible: false,
    prepare: (chat) => {
      chat.queue.enabled = true;
      chat.queue.items = items;
    },
  });
  return { ...rig, queue: rig.chat.queue };
}

/** Opens the full queue from the partial summary or from the search palette. */
async function openList(page: Page) {
  await awake(page);
  if (await opener(page).isVisible()) await opener(page).click();
  else await find(page, 'Toutes les demandes');
}

async function consult(page: Page, count = 100) {
  await openList(page);
  await expect(rows(page)).toHaveCount(count);
}

test('G5a · the 101st request after grouping opens its exact editor', { tag: '@flow' }, async ({ page }) => {
  const { queue, chat } = await start(page);
  await consult(page);
  await expect(view(page).getByText('100 demandes affichées sur 135')).toBeVisible();
  await expect(view(page).getByText('2 effets incertains · 130 questions · 3 propositions')).toBeVisible();
  await expect(rows(page).nth(2)).toContainText('3 questions');
  await expect(rows(page).nth(2)).toContainText('Échéance dépassée');
  // The limit of the list reads without scrolling. Each row has its date.
  await expect(view(page).getByText('Sans les agents bloqués ni les accès à vérifier')).toBeInViewport();
  await expect(rows(page).nth(1)).toContainText('Depuis 10:59');
  await expect(rows(page).nth(3)).toContainText('Depuis 08:51');

  await more(page).click();
  await expect(rows(page)).toHaveCount(135);
  await expect(view(page).getByText('135 demandes affichées · fin de la liste')).toBeVisible();
  await expect(more(page)).toHaveCount(0);
  // The reader continues where the first page ended.
  const item = queue.items[100];
  await expect(rows(page).nth(100)).toBeFocused();
  await expect(rows(page).nth(100)).toHaveAttribute('data-reference', queue.reference(item));
  expect(queue.calls).toHaveLength(2);

  const calls = journal(chat);
  await page.keyboard.press('Enter');
  await expect(view(page)).toHaveCount(0);
  await expect(page.locator(`[data-target="question:${item.ids[0]}"]`)).toBeVisible();
  await expect(headline(page)).toBeFocused();
  expect(calls.slice(0, 2)).toEqual([
    {
      attention: {
        epoch: 'demo',
        instance: queue.instance,
        row: {
          kind: 'question',
          reference: queue.reference(item),
          revision: expect.stringMatching(/^[0-9a-f]{64}$/),
        },
      },
    },
    { decision: { epoch: 'demo', id: item.ids[0] } },
  ]);
  expect(chat.decisions.calls).toEqual([]);
});

test('G5a · a group opens as one decision with all its questions', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await consult(page);
  await rows(page).nth(2).click();
  await expect(view(page)).toHaveCount(0);
  await expect(page.locator('[data-target="question:group"]')).toBeVisible();
  await expect(editor(page).getByText('Question 1 sur 3')).toBeVisible();
});

test('A linked question comes from below and comes back from the left unless motion is reduced', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) {
      const move = animate.apply(this, args);
      if (this.matches('[data-part=answer-page]')) move.pause();
      return move;
    };
  });
  await open(page, undefined, true, true);
  const panel = editor(page);
  const part = panel.locator('[data-part=answer-page]');
  const starts = () => part.evaluate((el) => el.getAnimations().map(({ effect }) => (effect as KeyframeEffect).getKeyframes()[0].translate));
  const finish = () => part.evaluate((el) => el.getAnimations().forEach((move) => move.finish()));
  await panel.getByRole('radio').first().check();
  await panel.getByRole('button', { name: 'Continuer' }).click();
  const position = panel.locator('[data-part=request-stands]');
  await expect(position).toHaveText('Question 2 sur 3, envoyées ensemble');
  await expect.poll(starts).toEqual(['0px 24px']);
  await finish();
  await panel.getByRole('button', { name: 'Retour' }).click();
  await expect(position).toHaveText('Question 1 sur 3, envoyées ensemble');
  await expect.poll(starts).toEqual(['-16px']);
  await finish();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await panel.getByRole('button', { name: 'Continuer' }).click();
  await expect(position).toHaveText('Question 2 sur 3, envoyées ensemble');
  await expect.poll(starts).toEqual([]);
});

test.describe('Linked answers in landscape', () => {
  test.use({ viewport: { width: 844, height: 390 }, isMobile: true, hasTouch: true });

  test('the first answer and its note fit above the send bar', { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true);
    const panel = await reviewChoices(page);
    const note = panel.getByText('Même présentation', { exact: true });
    const bar = panel.locator('[data-part=request-acts]');
    const bottom = await note.evaluate((el) => el.getBoundingClientRect().bottom);
    expect(bottom).toBeLessThanOrEqual(await bar.evaluate((el) => el.getBoundingClientRect().top));
  });
});

test('Linked answers stay together until all three have been read again', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await open(page, undefined, true, true);
  const panel = await reviewChoices(page);
  await expect(panel.getByText('3 réponses, pas encore parties')).toBeVisible();
  await expect(panel.getByText('Si une des questions change d’ici là, rien ne part.')).toBeVisible();
  await expect(panel.locator('[data-part=request-text]')).toHaveCount(3);
  await panel.getByRole('button', { name: 'Modifier la réponse 2' }).click();
  await expect(panel.locator('[data-part=request-stands]')).toHaveText('Question 2 sur 3, envoyées ensemble');
  await expect(panel.getByRole('textbox')).toHaveValue('Infobulle');
  await panel.getByRole('textbox').fill('Uniquement sur ordinateur');
  await panel.getByRole('button', { name: 'Revenir à la relecture' }).click();
  await expect(panel.getByText('Uniquement sur ordinateur')).toBeVisible();
  expect(chat.decisions.calls).toEqual([]);
});

test('G5a · an editor already on screen restarts from the revision just read', { tag: '@flow' }, async ({ page }) => {
  const { chat, queue } = await start(page);
  await expect(editor(page).getByText('Question 1 sur 3')).toBeVisible();
  await expect(editor(page).getByText('Texte corrigé')).toHaveCount(0);
  const { handle: decision } = chat.decisions;
  const { handle: attention } = queue;
  // Only the read verified by the queue carries the correction. The editor's own reads cannot catch up.
  let chosen = false;
  queue.handle = (q) => {
    const reply = attention(q);
    if (typeof reply !== 'object' || reply.state !== 'selected') return reply;
    chosen = true;
    return { ...reply, editor: 'rev-corrected' };
  };
  chat.decisions.handle = (q) => {
    const reply = decision(q);
    if (!chosen) return reply;
    chosen = false;
    const detail = structuredClone(reply) as { revision: string; questions: { text: string }[] };
    detail.revision = 'rev-corrected';
    detail.questions[0].text = 'Texte corrigé';
    return detail as unknown as ReturnType<typeof decision>;
  };
  await consult(page);
  /** The next read of the editor takes it back: on a slow machine that is before the click is over. */
  await Promise.all([editor(page).getByText('Texte corrigé').waitFor(), rows(page).nth(2).click()]);
  await expect(view(page)).toHaveCount(0);
});

test('G5a · same labels stay told apart by their reference', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await consult(page);
  await more(page).click();
  await expect(rows(page)).toHaveCount(135);
  const [a, b] = [queue.items[133], queue.items[134]];
  await expect(rows(page).nth(133)).toContainText(queue.reference(a).slice(0, 8));
  await expect(rows(page).nth(134)).toContainText(queue.reference(b).slice(0, 8));
  await rows(page).nth(134).click();
  await expect(view(page).getByText('fleet context --proposal p2', { exact: true })).toBeVisible();
  await expect(view(page).getByText('fleet context --proposal p1', { exact: true })).toHaveCount(0);
});

test('G5a · an unknown effect offers its exact reading and no action', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await consult(page);
  await rows(page).nth(1).click();
  const exact = view(page);
  await expect(exact.getByRole('heading', { name: 'Effet incertain' })).toBeFocused();
  await expect(exact.getByText('fleet context --proposal u1', { exact: true })).toBeVisible();
  await expect(exact.getByText(/sur ce poste/).first()).toBeVisible();
  await expect(exact.getByText(/peut différer/)).toBeVisible();
  await expect(exact.getByRole('button')).toHaveText(['Fermer', 'Retour à la liste']);
  await expect(exact.getByRole('link')).toHaveCount(0);
  await expect(exact).not.toContainText(/approve|settle|reject|renvoyer/i);
  await exact.getByRole('button', { name: 'Retour à la liste' }).click();
  await expect(rows(page)).toHaveCount(100);
  await expect(rows(page).nth(1)).toBeFocused();
});

test('G5a · a plan question keeps every member and stays read-only', { tag: '@flow' }, async ({ page }) => {
  const [plan] = entries('question', 1, now, 'plan');
  const { chat } = await start(page, {
    items: [{ ...plan, ids: ['plan0', 'plan1'], route: 'ownerTerminal', project: null, subject: null }],
  });
  await consult(page, 1);
  await expect(rows(page).first()).toContainText('Projet non précisé');
  const calls = journal(chat);
  await rows(page).first().click();
  await expect(view(page).getByText('fleet context --question plan0', { exact: true })).toBeVisible();
  await expect(view(page).getByText('fleet context --question plan1', { exact: true })).toBeVisible();
  expect(calls.filter((q) => q.decision)).toEqual([]);
});

test('G5a · without the capability nothing is offered or asked', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (b) => void (b.needsYou.proposals.more = 4), true, true, { now, eligible: false });
  await expect(editor(page)).toBeVisible();
  await expect(opener(page)).toHaveCount(0);
  await expect(page.locator('[data-part=day]')).toContainText('Quatre demandes ne sont pas dans ce relevé.');
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Toutes les demandes');
  await expect(page.getByRole('option', { name: 'Toutes les demandes' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  expect(rig.chat.queue.calls).toEqual([]);
});

test('G5a · only a gesture reads the queue, never the polling', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let reads = 0;
  const { queue } = await start(page, {
    adjust: (b) => {
      b.at = new Date(now + 1000 * ++reads).toISOString();
      // Every poll brings another board, so each one renders.
      b.needsYou.proposals.more = reads;
    },
  });
  const poll = async () => {
    // Each poll is scheduled after the previous answer, so the clock advances one interval at a time.
    for (let i = 0; i < 3; i++) {
      const before = reads;
      await page.clock.runFor(6_000);
      await expect.poll(() => reads).toBeGreaterThan(before);
    }
  };
  await poll();
  expect(queue.calls).toHaveLength(0);
  await consult(page);
  await poll();
  expect(queue.calls).toHaveLength(1);
  await expect(rows(page)).toHaveCount(100);
});

for (const [name, change] of [
  ['an insertion', (items: QueueItem[]) => void items.splice(1, 0, ...entries('unknown', 1, now, 'late'))],
  ['a removal', (items: QueueItem[]) => void items.splice(120, 1)],
  ['a revision', (items: QueueItem[]) => void items[110].version++],
] as const)
  test(`G5a · ${name} between pages ends the list, never page one`, { tag: '@flow' }, async ({ page }) => {
    const { queue } = await start(page);
    await consult(page);
    change(queue.items);
    await more(page).click();
    await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
    await expect(reload(page)).toBeFocused();
    expect(queue.calls).toHaveLength(2);
    await reload(page).click();
    await expect(rows(page)).toHaveCount(100);
    expect(queue.calls).toHaveLength(3);
    expect(queue.calls[2]).toEqual({ epoch: 'demo' });
  });

test('G5a · a continuation lives two minutes from the first page', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page, { items: entries('question', 250, now, 'n') });
  await consult(page);
  queue.now = now + 119_999;
  await more(page).click();
  await expect(rows(page)).toHaveCount(200);
  queue.now = now + 120_000;
  await more(page).click();
  await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
});

test('G5a · a vanished request never opens its neighbour', { tag: '@flow' }, async ({ page }) => {
  const { queue, chat } = await start(page);
  await consult(page);
  queue.items.splice(50, 1);
  const calls = journal(chat);
  await rows(page).nth(50).click();
  await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  /** Its closed dialog shows the session of the subject beside the conversation. */
  expect(calls.filter((call) => !call['agent-history'] && !call['agent-stream'])).toHaveLength(1);
});

for (const [name, reply] of [
  ['a newer revision', { revision: 'rev-newer' }],
  ['a replaced decision', { state: 'conflict', successor: 'updated' }],
  ['another decision', { id: 'n77' }],
] as const)
  test(`G5a · ${name} read by the editor is refused, not followed`, { tag: '@flow' }, async ({ page }) => {
    const { chat } = await start(page);
    await consult(page);
    const original = chat.decisions.handle;
    const asked: unknown[] = [];
    chat.decisions.handle = (q) => {
      asked.push(q.decision);
      return { ...(original(q) as object), ...reply } as ReturnType<typeof original>;
    };
    await rows(page).nth(60).click();
    await expect(view(page).getByText(/Cette demande a changé/)).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
    await expect(page.locator('[data-target="question:n58"], [data-target="question:updated"]')).toHaveCount(0);
    expect(asked.filter((q) => JSON.stringify(q) !== '{"epoch":"demo","id":"group"}')).toEqual([
      { epoch: 'demo', id: 'n58' },
    ]);
  });

test('G5a · a restart on the same database erases the list', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { queue } = await start(page);
  await consult(page);
  queue.restart();
  await page.clock.runFor(6_000);
  await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  expect(queue.calls).toHaveLength(1);
});

test('G5a · a restart ends the wait of a list asked for again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { queue, holdRequest } = await start(page);
  await consult(page);
  const held = holdRequest('attention');
  await reload(page).click();
  const waits = view(page).locator('button[data-waiting]');
  await expect(waits).toHaveCount(1);
  queue.restart();
  await page.clock.runFor(6_000);
  await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
  await expect(waits).toHaveCount(0);
  await reload(page).click();
  await expect.poll(held.calls).toBe(2);
});

test('G5a · a restart the board has not shown yet refuses every old row', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await consult(page);
  queue.restart({ known: false });
  await rows(page).nth(4).click();
  await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
});

for (const [name, failure] of [
  ['a lost connection', 'offline'],
  ['a busy daemon', 'unavailable'],
] as const)
  test(`G5a · ${name} on the board erases the private list`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const rig = await start(page);
    await consult(page);
    const held = rig.holdRequest('snapshot');
    await page.clock.runFor(6_000);
    await expect.poll(held.waiting).toBe(true);
    held.release(failure);
    await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
    expect(rig.queue.calls).toHaveLength(1);
  });

test('G5a · a failed read shows its category, not its text', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await consult(page);
  const held = rig.holdRequest('attention');
  await more(page).click();
  await expect.poll(held.waiting).toBe(true);
  held.release(secret);
  await expect(view(page).getByText(/Hors connexion/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText(secret);
});

test('G5a · a late page is ignored after closing and reopening', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page, { adjust: (b) => void (b.needsYou.questions.more = 1) });
  const old = rig.queue.handle({ epoch: 'demo' });
  rig.queue.calls.length = 0;
  const held = rig.holdRequest('attention');
  await openList(page);
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await expect(opener(page)).toBeFocused();
  const next = rig.holdRequest('attention');
  await opener(page).click();
  await expect.poll(next.waiting).toBe(true);
  held.release(old);
  await page.waitForTimeout(150);
  await expect(rows(page)).toHaveCount(0);
  next.release({ ...(old as object), rows: [], observed: 0, omitted: 0, next: null });
  await expect(view(page).getByText('Aucune demande dans cette liste.')).toBeVisible();
});

test('G5a · a page read before a restart never lands after it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page);
  const old = rig.queue.handle({ epoch: 'demo' });
  const held = rig.holdRequest('attention');
  await openList(page);
  await expect.poll(held.waiting).toBe(true);
  rig.queue.restart();
  await page.clock.runFor(6_000);
  await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
  held.release(old);
  await page.waitForTimeout(150);
  await expect(rows(page)).toHaveCount(0);
});

test('G5a · an exact reading that resolves after closing opens nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await consult(page);
  const held = rig.holdRequest('decision');
  await rows(page).nth(60).click();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  held.release(rig.chat.decisions.handle({ decision: { epoch: 'demo', id: 'n58' } }));
  await page.waitForTimeout(150);
  await expect(page.locator('[data-target="question:n58"]')).toHaveCount(0);
});

test('G5a · a refusal removes the list and its entry', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await consult(page);
  rig.options.refuse = true;
  await more(page).click();
  await expect(view(page)).toHaveCount(0);
  await expect(opener(page)).toHaveCount(0);
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Toutes les demandes');
  await expect(page.getByRole('option', { name: 'Toutes les demandes' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(places(page)).toBeVisible();
});

test('G5a · another source starts without the previous list', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const old = rig.queue.handle({ epoch: 'demo' });
  const held = rig.holdRequest('attention');
  await openList(page);
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await choose(page, 'macbook-work');
  await visit(page, 'Aujourd’hui');
  await expect(editor(page)).toBeVisible();
  held.release(old);
  await page.waitForTimeout(150);
  await expect(view(page)).toHaveCount(0);
  rig.queue.calls.length = 0;
  await consult(page);
  await rows(page).first().click();
  await expect(view(page).getByText(/sur macbook-work/).first()).toBeVisible();
});

test('G5a · a pending send keeps its place over another request', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await start(page);
  const card = await reviewChoices(page);
  rig.chat.decisions.flags.lost = true;
  const held = rig.holdRequest('decision');
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
  await find(page, 'Toutes les demandes');
  await expect(rows(page).first()).toBeVisible();
  const before = rig.queue.calls.length;
  await rows(page).nth(60).click();
  await expect(view(page).getByText(/Un envoi attend sa confirmation/)).toBeVisible();
  await expect(rows(page)).toHaveCount(100);
  expect(rig.queue.calls).toHaveLength(before);
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-target="question:group"]')).toBeVisible();
  held.release('timeout');
});

test('G5a · opening a request keeps the draft of the other', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await editor(page).getByRole('radio', { name: /Griser/ }).check();
  await editor(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await editor(page).getByRole('textbox').fill('Même présentation');
  await consult(page);
  await rows(page).nth(60).click();
  await expect(page.locator('[data-target="question:n58"]')).toBeVisible();
  await consult(page);
  await rows(page).nth(2).click();
  await expect(page.locator('[data-target="question:group"]')).toBeVisible();
  await expect(editor(page).getByRole('textbox')).toHaveValue('Même présentation');
  expect(chat.decisions.calls).toEqual([]);
});

test('G5a · the list shows no free text and stores nothing', { tag: '@flow' }, async ({ page }) => {
  const traces: string[] = [];
  page.on('console', (m) => traces.push(m.text()));
  page.on('pageerror', (e) => traces.push(String(e)));
  const { queue } = await start(page, {
    adjust: (b) => {
      b.needsYou.proposals.items = [{ agent: 'slack', summary: secret }];
      b.needsYou.unknown.items = [{ agent: 'slack', summary: secret }];
    },
  });
  const stored = () => page.evaluate(() => JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage }));
  const before = await stored();
  await consult(page);
  await more(page).click();
  await expect(rows(page)).toHaveCount(135);
  await rows(page).nth(134).click();
  await expect(view(page).getByText('fleet context --proposal p2', { exact: true })).toBeVisible();
  expect(await view(page).innerHTML()).not.toContain(secret);
  expect(await stored()).toBe(before);
  expect(JSON.stringify(queue.calls)).not.toContain(secret);
  expect(traces.join('\n')).not.toContain(secret);
});

test('G5a · blocked agents and accesses stay a separate partial summary', { tag: '@flow' }, async ({ page }) => {
  await start(page, {
    items: entries('unknown', 1, now, 'u'),
    adjust: (b) => {
      b.needsYou.blocked = { items: [{ name: 'worker' }], more: 2 };
      b.needsYou.trust = { items: [{ project: 'api' }], more: 0 };
    },
  });
  await consult(page, 1);
  const apart = view(page).getByRole('note', { name: 'Hors de cette liste' });
  await expect(apart).toContainText('3 sessions bloquées · 1 accès à vérifier');
  await expect(apart).toContainText('résumé partiel du relevé');
  await expect(apart).toContainText('fleet control');
  await expect(view(page).getByText('1 demande affichée · fin de la liste')).toBeVisible();
});

for (const [width, height, colorScheme] of [
  [900, 650, 'light'],
  [900, 650, 'dark'],
  [1680, 910, 'light'],
  [1680, 910, 'dark'],
] as const)
  test(
    `G5a · the queue reads at ${width}×${height} ${colorScheme}`,
    { tag: '@component' },
    async ({ page }) => {
      await page.setViewportSize({ width, height });
      await page.emulateMedia({ colorScheme });
      await start(page);
      await consult(page);
      const check = async () => {
        expect(await filled(page)).toEqual([]);
        expect(await faint(page)).toEqual([]);
        expect(await faint(page, 'texts')).toEqual([]);
        // The dialog scrolls once, downwards only.
        const scrolls = await view(page).evaluate((el) =>
          [el, ...el.querySelectorAll('*')]
            .filter((x) => /auto|scroll/.test(getComputedStyle(x).overflowY) && x.scrollHeight > x.clientHeight + 1)
            .map((x) => x.scrollWidth <= x.clientWidth),
        );
        expect(scrolls.length).toBeLessThanOrEqual(1);
        expect(scrolls).not.toContain(false);
      };
      await check();
      await rows(page).nth(1).click();
      await expect(view(page).getByRole('heading', { name: 'Effet incertain' })).toBeVisible();
      await check();
    },
  );

test('G5a · an omitted decision can be reached directly from the partial summary', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page, { adjust: (b) => {
    for (const list of Object.values(b.needsYou)) {
      list.items = [];
      list.more = 0;
    }
    b.needsYou.questions.more = 31;
  } });
  const opening = page.locator('[data-part=top]');
  await expect(opening).toContainText('31 demandes ne sont pas dans ce relevé.');
  expect(queue.calls).toHaveLength(0);
  await expect(opening).not.toContainText('fleet control', { timeout: 1000 });
  const access = opening.getByRole('button', { name: 'Toutes les demandes' });
  await access.press('Enter');
  await expect(rows(page)).toHaveCount(100);
  await page.keyboard.press('Escape');
  await expect(access).toBeFocused();
  expect(queue.calls).toHaveLength(1);
});

test('G5a · the first page can already be stale when the epoch changes', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  queue.epoch = 'new-database';
  await openList(page);
  await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible({ timeout: 1200 });
  expect(queue.calls).toHaveLength(1);
});

for (const changed of ['repeated row', 'different totals']) {
  test(`G5a · a continuation cannot silently splice in a page with ${changed}`, { tag: '@flow' }, async ({ page }) => {
    const { queue } = await start(page);
    const handle = queue.handle;
    let first: ReturnType<typeof handle>;
    queue.handle = (q) => {
      const result = handle(q);
      if (typeof result === 'object' && result.state === 'page') {
        if (!('cursor' in q)) first = result;
        else if (typeof first === 'object' && first.state === 'page') {
          if (changed === 'repeated row') result.rows[0] = first.rows[10];
          else {
            result.totals.unknown.total += 1;
            result.totals.unknown.observed += 1;
            result.totals.question.total -= 1;
            result.totals.question.observed -= 1;
          }
        }
      }
      return result;
    };
    await consult(page);
    await more(page).click();
    await expect(view(page).getByText(/Réponse de Fleet illisible/)).toBeVisible({ timeout: 1200 });
    await expect(rows(page)).toHaveCount(0);
    expect(queue.calls).toHaveLength(2);
  });
}
