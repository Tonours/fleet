import { expect, test, type Page } from '@playwright/test';
import { repositories, type AccessItem } from './access';
import { entries } from './queue';
import { choose, faint, filled, find, journal, machine, offers, open, openCheck, places, poll, request, source, today, unmarked, visit } from './rig';
import type { Reading } from '../src/desktop';

const now = Date.parse('2026-12-15T10:00:00Z');
const secret = '/Users/owner/clients/secret-path';
const name = 'Accès par dépôt';
/** The list is a part of the page of its machine. */
const view = (page: Page) => page.getByRole('region', { name: 'Accès', exact: true });
const rows = (page: Page) => view(page).locator('[data-reference]');
const more = (page: Page) => view(page).getByRole('button', { name: 'Afficher la suite' });
const reload = (page: Page) => view(page).getByRole('button', { name: 'Vérifier à nouveau' });
const queue = (page: Page) => page.getByRole('dialog', { name: 'Toutes les demandes' });
const editor = (page: Page) => page.locator('[data-part=ask-decision]');

test.use({ timezoneId: 'Europe/Paris' });

/** Two bindings of one `api` project without trust, one trusted, then one `web`. */
const pair = () => [...repositories('api', false, true, false), ...repositories('web', false)];
/** 130 bindings without trust: past the board's cut and past one page. */
const crowd = () => Array.from({ length: 65 }, (_, i) => repositories('p' + i, false, false)).flat();

function empty(b: Reading) {
  for (const list of Object.values(b.needsYou)) {
    list.items = [];
    list.more = 0;
  }
  b.prs = null;
  b.desktop.missions = [];
  b.desktop.agents = [];
}

async function start(
  page: Page,
  { items = pair(), adjust, attention = false }: {
    items?: AccessItem[];
    adjust?: (b: Reading) => void;
    attention?: boolean;
  } = {},
) {
  const rig = await open(page, adjust, true, true, {
    now,
    eligible: false,
    prepare: (chat) => {
      chat.access.enabled = true;
      chat.access.items = items;
      chat.queue.enabled = attention;
    },
  });
  return { ...rig, access: rig.chat.access };
}

async function consult(page: Page, count: number) {
  await find(page, name);
  await expect(rows(page)).toHaveCount(count);
}

test('G5b · two homonyms read apart, then one opens its exact guidance', { tag: '@flow' }, async ({ page }) => {
  const copied: string[] = [];
  await page.exposeFunction('copied', (text: string) => void copied.push(text));
  await page.addInitScript(() => {
    const { copied } = window as unknown as { copied: (text: string) => Promise<void> };
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: copied } });
  });
  const { access, chat } = await start(page);
  await consult(page, 3);
  await expect(view(page).getByText('Claude Code ne fait pas encore confiance à 3 accès.')).toBeInViewport();
  await expect(view(page).getByText('4 accès vérifiés · relevé de 11:00')).toBeInViewport();
  await expect(rows(page).nth(0)).toContainText('api · dépôt 1 sur 3');
  await expect(rows(page).nth(1)).toContainText('api · dépôt 3 sur 3');
  for (const [at, item] of [[0, 0], [1, 2], [2, 3]]) {
    await expect(rows(page).nth(at)).toContainText('Réf. ' + access.reference(access.items[item]).slice(0, 8));
    await expect(rows(page).nth(at)).toContainText('Confiance non accordée');
  }
  await expect(more(page)).toHaveCount(0);

  const calls = journal(chat);
  await rows(page).nth(1).click();
  await expect(view(page).getByRole('heading', { name: 'Confiance non accordée' })).toBeFocused();
  await expect(view(page)).toContainText('api · dépôt 3 sur 3');
  await expect(view(page).getByText('fleet config show projects/api.md', { exact: true })).toBeVisible();
  await expect(view(page).getByText(/sur ce poste/).first()).toBeVisible();
  // Inspection only: nothing here approves, writes or leads anywhere.
  await expect(view(page).getByRole('button')).toHaveText(['Copier', 'Vérifier à nouveau', 'Retour à la liste']);
  await view(page).getByRole('button', { name: 'Copier' }).click();
  await expect.poll(() => copied).toEqual(['fleet config show projects/api.md']);
  await expect(view(page).getByRole('link')).toHaveCount(0);
  expect(calls).toEqual([
    {
      access: {
        epoch: 'demo',
        instance: access.instance,
        row: { reference: access.reference(access.items[2]) },
      },
    },
  ]);
  await view(page).getByRole('button', { name: 'Retour à la liste' }).click();
  await expect(rows(page).nth(1)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
  expect(access.calls).toHaveLength(2);
});

test('G5b · checking again from the exact access reads a fresh list without granting trust', { tag: '@flow' }, async ({ page }) => {
  const { access, holdRequest } = await start(page, { items: repositories('api', false) });
  await consult(page, 1);
  await rows(page).first().click();
  const exact = view(page).getByRole('group', { name: 'Détail exact' });
  await expect(exact).toContainText('Confiance non accordée');
  const held = holdRequest('access');
  await exact.getByRole('button', { name: 'Vérifier à nouveau' }).click();
  await expect.poll(held.waiting).toBe(true);
  await expect(view(page).locator('[data-part=reload]')).toHaveAttribute('aria-disabled', 'true');
  access.items[0].trusted = true;
  held.pass();
  await expect(view(page)).toContainText('Claude Code fait confiance au seul accès vérifié.');
  await expect(rows(page)).toHaveCount(0);
  await expect.poll(() => access.calls.at(-1)).toEqual({ epoch: 'demo' });
});

test('G5b · a project without a safe name gives no command', { tag: '@flow' }, async ({ page }) => {
  await start(page, { items: repositories(null, false) });
  await consult(page, 1);
  await expect(rows(page).first()).toContainText('Projet non précisé · dépôt 1 sur 1');
  await rows(page).first().click();
  await expect(view(page).getByRole('heading', { name: 'Confiance non accordée' })).toBeFocused();
  await expect(view(page).locator('code, pre')).toHaveCount(0);
  await expect(view(page)).toContainText(/sur ce poste/);
});

test('G5b · the 101st access is reached, and focus continues there', { tag: '@flow' }, async ({ page }) => {
  const { access } = await start(page, { items: crowd() });
  await consult(page, 100);
  await expect(view(page).getByText('100 affichés sur 130')).toBeVisible();
  await more(page).click();
  await expect(rows(page)).toHaveCount(130);
  await expect(rows(page).nth(100)).toBeFocused();
  await expect(rows(page).nth(100)).toHaveAttribute('data-reference', access.reference(access.items[100]));
  await expect(more(page)).toHaveCount(0);
  const references = await rows(page).evaluateAll((all) => all.map((el) => el.getAttribute('data-reference')));
  expect(new Set(references).size).toBe(130);
  expect(access.calls).toHaveLength(2);
});

// The four readings that show no row. Only the first one may say that all is well.
for (const [title, { items, source }, says, never] of [
  ['all trusted', { items: repositories('api', true, true) }, /fait confiance aux 2 accès vérifiés/, /non vérifiable|illisible/],
  ['no binding', { items: [] }, /Aucun dépôt à vérifier/, /fait confiance/],
  ['a partial check', { items: repositories('api', true, null) }, /1 accès n’a pas pu être vérifié/, /fait confiance/],
  ['nothing verified', { items: repositories('api', null, null) }, /2 accès n’ont pas pu être vérifiés/, /fait confiance|Aucun dépôt/],
  ['an unread source', { items: repositories('api', null), source: 'unresolved' }, /configuration de Claude Code.*illisible/, /fait confiance|Aucun dépôt/],
  ['an unread source without any binding', { items: [], source: 'unresolved' }, /configuration de Claude Code.*illisible/, /fait confiance|Aucun dépôt/],
] as [string, { items: AccessItem[]; source?: 'unresolved' }, RegExp, RegExp][])
  test(`G5b · ${title} reads as exactly that`, { tag: '@flow' }, async ({ page }) => {
    const { access } = await start(page, { items });
    if (source) access.source = source;
    await find(page, name);
    await expect(view(page).getByText(says)).toBeVisible();
    await expect(view(page).getByText(/relevé de 11:00$/i)).toBeVisible();
    await expect(view(page)).not.toContainText(never);
    const unread = items.filter(({ trusted }) => trusted === null).length;
    await expect(view(page).getByText(/^\d+ accès n’(a|ont) pas pu être vérifiés? :/), 'none is left out').toHaveText(unread ? [RegExp(`^${unread} accès`)] : []);
    await expect(rows(page)).toHaveCount(0);
    await expect(reload(page)).toBeVisible();
  });

test('G5b · listed accesses keep the unverified ones in sight', { tag: '@flow' }, async ({ page }) => {
  await start(page, { items: repositories('api', false, null, null) });
  await consult(page, 1);
  await expect(view(page).getByText('Claude Code ne fait pas encore confiance à 1 accès.')).toBeInViewport();
  await expect(view(page).getByText(/2 accès n’ont pas pu être vérifiés/)).toBeInViewport();
});

for (const [absent, says] of [
  ['busy', /Une autre vérification est en cours/],
  ['timedOut', /a pris trop de temps/],
] as const) {
  test(`G5b · ${absent} on the first page shows no list and waits`, { tag: '@flow' }, async ({ page }) => {
    const { access } = await start(page);
    access.absent = absent;
    await find(page, name);
    await expect(view(page).getByText(says)).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
    await expect(view(page)).not.toContainText(/fait confiance|Aucun dépôt/);
    await expect(view(page).getByRole('heading')).toBeFocused();
    expect(access.calls).toHaveLength(1);
    access.absent = undefined;
    await reload(page).click();
    await expect(rows(page)).toHaveCount(3);
    expect(access.calls[1]).toEqual({ epoch: 'demo' });
  });

  test(`G5b · ${absent} later keeps the dated list, without a retry`, { tag: '@flow' }, async ({ page }) => {
    const { access } = await start(page, { items: crowd() });
    await consult(page, 100);
    access.absent = absent;
    await more(page).click();
    await expect(view(page).getByText(says)).toBeInViewport();
    await expect(rows(page)).toHaveCount(100);
    await rows(page).nth(2).click();
    await expect(view(page).getByRole('listitem').nth(2), 'said beside what was pressed').toContainText(says);
    await expect(view(page).getByRole('heading', { name: 'Confiance non accordée' })).toHaveCount(0);
    expect(access.calls).toHaveLength(3);
    await reload(page).click();
    await expect(view(page).getByRole('list')).not.toContainText(says);
    await expect(view(page).getByText(says)).toBeInViewport();
    await expect(rows(page)).toHaveCount(100);
    expect(access.calls).toHaveLength(4);
    access.absent = undefined;
    await more(page).click();
    await expect(rows(page)).toHaveCount(130);
    await expect(view(page).getByText(says)).toHaveCount(0);
  });
}

test('G5b · without the capability nothing new is offered or asked', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(
    page,
    (b) => {
      empty(b);
      b.needsYou.trust = { items: [{ project: 'api' }], more: 1 };
    },
    true,
    true,
    { now, eligible: false, prepare: (chat) => void (chat.queue.enabled = true) },
  );
  expect(await offers(page)).toEqual([]);
  // Older peers keep their terminal guidance, on the board and in the queue.
  await openCheck(page);
  await expect(request(page)).toContainText('api, à vérifier\u00a0:');
  await expect(request(page)).toContainText('fleet control');
  await find(page, 'Toutes les demandes');
  await expect(queue(page).getByRole('note')).toContainText('fleet control');
  await expect(queue(page).getByRole('button', { name: /accès par dépôt/ })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(await machine(page)).toBeVisible();
  await expect(view(page)).toHaveCount(0);
  expect(rig.chat.access.calls).toEqual([]);
});

test('G5b · access alone is reached with an empty board', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { adjust: empty });
  await expect(page.getByRole('button', { name: 'Toutes les demandes' })).toHaveCount(0);
  await expect(request(page)).toHaveAccessibleName('À commencer');
  await consult(page, 3);
  await expect(view(page).getByRole('button', { name: 'Retour aux demandes' })).toHaveCount(0);
  expect(chat.queue.calls).toEqual([]);
});

test('G5b · the partial summary leads to the exact accesses', { tag: '@flow' }, async ({ page }) => {
  const { access } = await start(page, {
    adjust: (b) => {
      empty(b);
      b.needsYou.trust = { items: [{ project: 'api' }, { project: 'api' }], more: 1 };
    },
  });
  await openCheck(page);
  await expect(request(page).locator('h2')).toHaveText('Claude Code ne fait pas encore confiance à ce dépôt.');
  await expect(page.locator('[data-part=opening]')).not.toContainText('fleet control');
  const link = request(page).getByRole('button', { name: 'Voir les accès' });
  expect(access.calls).toHaveLength(0);
  await link.press('Enter');
  await expect(rows(page)).toHaveCount(3);
  // The board's count and this one answer two questions: neither corrects the other.
  await expect(view(page)).not.toContainText(/relevé partiel|sur 3 accès du relevé/);
  await expect(view(page).getByRole('heading')).toBeFocused();
  await visit(page, 'Aujourd’hui');
  await expect(link).toBeVisible();
  expect(access.calls).toHaveLength(1);
});

test('G5b · blocked agents keep their own guidance beside the accesses', { tag: '@flow' }, async ({ page }) => {
  await start(page, {
    adjust: (b) => {
      empty(b);
      b.needsYou.blocked = { items: [], more: 2 };
      b.needsYou.trust.more = 1;
    },
  });
  const opening = page.locator('[data-part=day] p').filter({ hasText: 'Trois demandes ne sont pas dans ce relevé.' });
  await expect(opening).toBeVisible();
  await expect(opening.getByRole('button')).toHaveText(['Voir les accès']);
  await expect(opening).toContainText(/Consulte le détail sur ce poste avec fleet control/);
});

test('G5b · the queue leads to the accesses and back, and each way is a gesture of its own', { tag: '@flow' }, async ({ page }) => {
  const { access, chat } = await start(page, {
    attention: true,
    adjust: (b) => {
      empty(b);
      b.needsYou.trust.more = 3;
      b.needsYou.unknown.more = 2;
    },
  });
  chat.queue.items = entries('unknown', 2, now, 'u');
  const all = page.getByRole('button', { name: 'Toutes les demandes' });
  await all.click();
  const apart = queue(page).getByRole('note', { name: 'Hors de cette liste' });
  await expect(apart).not.toContainText('fleet control');
  await apart.getByRole('button', { name: 'Voir les accès par dépôt' }).click();
  await expect(rows(page)).toHaveCount(3);
  await expect(queue(page)).toHaveCount(0);
  // Going back is a gesture of its own: it reads the queue again, dated anew.
  const back = view(page).getByRole('button', { name: 'Retour aux demandes' });
  await back.click();
  await expect(queue(page).locator('[data-reference]')).toHaveCount(2);
  expect(chat.queue.calls).toHaveLength(2);
  expect(access.calls).toHaveLength(1);
  await page.keyboard.press('Escape');
  await expect(back).toBeFocused();

  await back.click();
  await apart.getByRole('button', { name: 'Voir les accès par dépôt' }).click();
  await expect.poll(() => access.calls.length).toBe(2);
  await expect(rows(page)).toHaveCount(3);
  await expect(queue(page)).toHaveCount(0);
  expect(chat.queue.calls).toHaveLength(3);
  // Asked for from elsewhere, the page has no way back to a queue that its owner has left.
  await visit(page, 'Aujourd’hui');
  await machine(page);
  await expect(rows(page)).toHaveCount(3);
  await expect(back).toHaveCount(0);
});

for (const early of [true, false])
  test(`G5b · Escape ${early ? 'before' : 'after'} the first focus of a queue reached from the accesses returns to its opener`, { tag: '@flow' }, async ({ page }) => {
    // A dialog takes its first focus in an animation frame, which a busy machine can delay past a key press.
    await page.addInitScript(() => {
      const request = window.requestAnimationFrame.bind(window);
      const held: FrameRequestCallback[] = [];
      let holding = false;
      window.requestAnimationFrame = (frame) => (holding ? -held.push(frame) : request(frame));
      window.addEventListener('test:hold-frames', () => {
        holding = true;
      });
      window.addEventListener('test:run-frames', () => {
        holding = false;
        for (const frame of held.splice(0)) frame(performance.now());
      });
    });
    const frames = (step: 'hold' | 'run') =>
      page.evaluate((type) => void window.dispatchEvent(new Event(type)), `test:${step}-frames`);
    const { chat } = await start(page, {
      attention: true,
      adjust: (b) => {
        empty(b);
        b.needsYou.trust.more = 3;
        b.needsYou.unknown.more = 2;
      },
    });
    chat.queue.items = entries('unknown', 2, now, 'u');
    await page.getByRole('button', { name: 'Toutes les demandes' }).click();
    await queue(page).getByRole('button', { name: 'Voir les accès par dépôt' }).click();
    await expect(rows(page)).toHaveCount(3);
    await frames('hold');
    const back = view(page).getByRole('button', { name: 'Retour aux demandes' });
    await back.click();
    await expect(queue(page).locator('[data-reference]')).toHaveCount(2);
    const dismiss = queue(page).getByRole('button', { name: 'Fermer' });
    await expect(dismiss).not.toBeFocused();
    if (!early) {
      await frames('run');
      await expect(dismiss).toBeFocused();
    }
    await page.keyboard.press('Escape');
    await expect(queue(page)).toHaveCount(0);
    await expect(back).toBeFocused();
    if (early) await frames('run');
    await expect(back).toBeFocused();
  });

test('G5b · after an error the way back still reads nothing by itself', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page, { attention: true });
  await find(page, 'Toutes les demandes');
  const held = rig.holdRequest('access');
  await queue(page).getByRole('button', { name: 'Voir les accès par dépôt' }).click();
  await expect.poll(held.waiting).toBe(true);
  held.release(secret);
  await expect(view(page).getByText(/Hors connexion/)).toBeVisible();
  await expect(reload(page)).toBeVisible();
  await expect(view(page).getByRole('button', { name: 'Retour aux demandes' })).toBeVisible();
  // The board is read again, then once more: the first of them has reached the page.
  for (let i = 0; i < 2; i++) await poll(page);
  expect([held.calls(), rig.chat.access.calls.length]).toEqual([1, 0]);
  expect(rig.chat.queue.calls).toHaveLength(1);
  await expect(page.locator('body')).not.toContainText(secret);
});

test('G5b · only a gesture checks the files, never the polling', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let reads = 0;
  const { access } = await start(page, {
    adjust: (b) => {
      b.at = new Date(now + 1000 * ++reads).toISOString();
      b.needsYou.trust.more = reads;
    },
  });
  const poll = async () => {
    for (let i = 0; i < 3; i++) {
      const before = reads;
      await page.clock.runFor(6_000);
      await expect.poll(() => reads).toBeGreaterThan(before);
    }
  };
  await poll();
  expect(access.calls).toHaveLength(0);
  await consult(page, 3);
  await poll();
  expect(access.calls).toHaveLength(1);
  await expect(rows(page)).toHaveCount(3);
});

test('G5b · a change between pages ends the list, never page one', { tag: '@flow' }, async ({ page }) => {
  const { access } = await start(page, { items: crowd() });
  await consult(page, 100);
  access.items[120].trusted = true;
  await more(page).click();
  await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible();
  await expect(view(page).locator('p[data-tone=warning]')).toHaveCount(1);
  await expect(rows(page)).toHaveCount(0);
  await expect(reload(page)).toBeFocused();
  expect(access.calls).toHaveLength(2);
  await reload(page).click();
  await expect(rows(page)).toHaveCount(100);
  expect(access.calls[2]).toEqual({ epoch: 'demo' });
});

test('G5b · an access trusted or replaced meanwhile never opens its neighbour', { tag: '@flow' }, async ({ page }) => {
  const { access } = await start(page);
  await consult(page, 3);
  access.items[0] = { ...access.items[0], total: 4 };
  await rows(page).nth(0).click();
  await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  await expect(view(page).getByRole('heading', { name: 'Confiance non accordée' })).toHaveCount(0);
  expect(access.calls).toHaveLength(2);
});

test('G5b · a restart the board has not shown yet refuses every old row', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await consult(page, 3);
  chat.queue.restart({ known: false });
  await rows(page).nth(0).click();
  await expect(view(page).getByText(/La liste a changé ou expiré/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
});

for (const cause of ['a restart', 'another journal', 'a failed board read', 'a lost capability'] as const)
  for (const shown of ['the list', 'its exact reading'] as const)
    test(`G5b · ${cause} erases ${shown}`, { tag: '@flow' }, async ({ page }) => {
      await page.clock.install({ time: now });
      let epoch = 'demo';
      const rig = await start(page, { adjust: (b) => void (b.desktop.feed.cursor.epoch = epoch) });
      const { access, chat } = rig;
      await consult(page, 3);
      if (shown === 'its exact reading') {
        await rows(page).nth(0).click();
        await expect(view(page).getByRole('heading', { name: 'Confiance non accordée' })).toBeVisible();
      }
      const asked = access.calls.length;
      if (cause === 'a restart') chat.queue.restart();
      if (cause === 'another journal') epoch = 'another';
      if (cause === 'a lost capability') access.enabled = false;
      if (cause === 'a failed board read') {
        const held = rig.holdRequest('snapshot');
        await page.clock.runFor(6_000);
        await expect.poll(held.waiting).toBe(true);
        held.release('unavailable');
      } else await page.clock.runFor(6_000);
      if (cause === 'a lost capability') await expect(view(page)).toHaveCount(0);
      else {
        await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
        await expect(view(page).locator('[data-tone=warning]'), 'the link ended, not the reading').toHaveCount(0);
        await expect(view(page)).not.toContainText(/dépôt 1 sur 3|accès vérifiés|Confiance non accordée/);
      }
      if (cause !== 'a failed board read') expect(await offers(page)).toEqual(cause === 'a lost capability' ? [] : [name]);
      expect(access.calls).toHaveLength(asked);
    });

test('G5b · a page read before closing or a restart never lands after it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page);
  const old = rig.access.handle({ epoch: 'demo' });
  const held = rig.holdRequest('access');
  await find(page, name);
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
  const next = rig.holdRequest('access');
  await find(page, name);
  await expect.poll(next.waiting).toBe(true);
  held.release(old);
  await page.clock.runFor(150);
  await expect(rows(page)).toHaveCount(0);
  rig.chat.queue.restart();
  await page.clock.runFor(6_000);
  await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
  next.release(old);
  await page.clock.runFor(150);
  await expect(rows(page)).toHaveCount(0);
});

test('G5b · a refusal removes the list and every entry to it', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page, { items: crowd(), adjust: (b) => void (b.needsYou.trust.more = 2) });
  await consult(page, 100);
  const next = rig.holdRequest('access');
  await more(page).click();
  await expect.poll(next.waiting).toBe(true);
  next.release('refused');
  await expect(view(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: /accès par dépôt/i })).toHaveCount(0);
  expect(await offers(page)).toEqual([]);
  await expect(places(page)).toBeVisible();
});

test('G5b · another source starts empty and names its own host', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await consult(page, 3);
  rig.access.calls.length = 0;
  const held = rig.holdRequest('access');
  await choose(page, 'macbook-work');
  await expect(source(page)).toHaveAccessibleName(/macbook-work, tout est à jour/);
  await expect.poll(held.waiting).toBe(true);
  await expect(view(page)).toHaveText('AccèsVérification des accès…');
  held.pass();
  await expect(rows(page)).toHaveCount(3);
  expect(rig.access.calls).toEqual([{ epoch: 'demo' }]);
  await rows(page).first().click();
  await expect(view(page).getByText(/sur macbook-work/).first()).toBeVisible();
  await expect(page.getByRole('region', { name: 'macbook-work', exact: true })).not.toContainText(/ce poste/i);
});

for (const changed of ['a repeated row', 'other counts', 'another instant'])
  test(`G5b · a continuation with ${changed} is not spliced in`, { tag: '@flow' }, async ({ page }) => {
    const { access } = await start(page, { items: crowd() });
    const handle = access.handle;
    let first: ReturnType<typeof handle>;
    access.handle = (q) => {
      const result = handle(q);
      if (typeof result !== 'object' || result.state !== 'page') return result;
      if (!('cursor' in q)) return (first = result);
      if (typeof first !== 'object' || first.state !== 'page') return result;
      if (changed === 'a repeated row') result.rows[0] = first.rows[10];
      if (changed === 'other counts') result.counts.unresolved += 1;
      if (changed === 'another instant') result.at += 1;
      return result;
    };
    await consult(page, 100);
    await more(page).click();
    await expect(view(page).getByText(/Réponse de Fleet illisible/)).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
  });

test('G5b · the checks leave drafts alone, store nothing and show no path', { tag: '@flow' }, async ({ page }) => {
  const traces: string[] = [];
  page.on('console', (m) => traces.push(m.text()));
  page.on('pageerror', (e) => traces.push(String(e)));
  const { chat } = await start(page);
  await editor(page).getByRole('radio', { name: /Griser/ }).check();
  await editor(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await editor(page).getByRole('textbox').fill('Même présentation');
  const stored = () => page.evaluate(() => JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage }));
  const before = await stored();
  const top = await page.getByRole('main').evaluate((el) => el.scrollTop);
  await consult(page, 3);
  await rows(page).nth(0).click();
  await expect(view(page).getByRole('heading', { name: 'Confiance non accordée' })).toBeFocused();
  expect(await view(page).innerHTML()).not.toMatch(/\/(Users|home|tmp)\//);
  await page.keyboard.press('Escape');
  await expect(rows(page).nth(0), 'it closes the detail first').toBeFocused();
  await visit(page, 'Aujourd’hui');
  await expect.poll(() => page.getByRole('main').evaluate((el) => el.scrollTop)).toBe(top);
  await expect(editor(page).getByRole('textbox')).toHaveValue('Même présentation');
  expect(await stored()).toBe(before);
  expect(chat.decisions.calls).toEqual([]);
  expect(traces).toEqual([]);
});

test('Four repository checks fit together on a large desktop', { tag: '@component' }, async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await start(page, { items: [...repositories('api', false, false, false, false), ...repositories('web', null)] });
  await consult(page, 4);
  await expect(rows(page).last()).toBeInViewport({ ratio: 1 });
  await expect(view(page).getByRole('button', { name: 'Vérifier à nouveau' })).toBeInViewport({ ratio: 1 });
});

for (const [width, height] of [[900, 650], [1280, 800], [1680, 910]] as const)
  for (const colorScheme of ['light', 'dark'] as const)
    test(`G5b · the accesses read at ${width}×${height} ${colorScheme}`, { tag: '@component' }, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await page.emulateMedia({ colorScheme });
      await start(page, { items: [...crowd(), ...repositories('api', null)], attention: true });
      await consult(page, 100);
      const check = async () => {
        await expect.poll(() => filled(page)).toEqual([]);
        await expect.poll(() => faint(page)).toEqual([]);
        await expect.poll(() => faint(page, 'texts')).toEqual([]);
        // The page scrolls once, downwards only.
        const scrolls = () => page.locator('[data-part=machine]').evaluate((el) =>
          [el, ...el.querySelectorAll('*')]
            .filter((x) => /auto|scroll/.test(getComputedStyle(x).overflowY) && x.scrollHeight > x.clientHeight + 1)
            .map((x) => x.scrollWidth <= x.clientWidth),
        );
        await expect.poll(async () => (await scrolls()).filter((down) => !down)).toEqual([]);
        await expect.poll(async () => (await scrolls()).length).toBeLessThanOrEqual(1);
      };
      await check();
      for (const at of [1, 60]) {
        const row = rows(page).nth(at);
        const place = async () => Math.round((await row.boundingBox())!.y);
        await row.focus();
        const before = await place();
        await row.press('Enter');
        await expect(view(page).getByRole('heading', { name: 'Confiance non accordée' })).toBeInViewport();
        if (at === 1) {
          await check();
          expect(await unmarked(page)).toEqual([]);
        }
        await view(page).getByRole('button', { name: 'Retour à la liste' }).click();
        await expect(row).toBeFocused();
        // Coming back does not move the list under the reader.
        await expect.poll(place).toBe(before);
        await expect(row).toBeInViewport();
      }
    });
