import { expect, test, type Page } from '@playwright/test';
import { afternoon, day, every, name, portal, search, subjects } from './beside';
import { order } from './factory';
import { personal, personalPage } from './personal';
import { entries } from './queue';
import { confirm, find, here, invitation, menu, open, result, seedMessages, visit } from './rig';
import { finger, goBack, pocket, small } from './phone';

test.use({ ...small, timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
/** Fleet goes back to the day, its home. Nothing of the app is left in the history there: the phone leaves it. */
async function leaves(page: Page, from: 'Fleet' | 'Aujourd’hui' = 'Fleet') {
  await expect(here(page)).toHaveText(new RegExp(`^${from}`));
  if (from === 'Fleet') await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
  await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
  await page.goBack();
  expect(page.url()).toBe('about:blank');
}

test('the back button closes what is open, the last one first, then leaves the app', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true, {
    now,
    eligible: false,
    prepare: ({ queue }) => {
      queue.enabled = true;
      queue.items = entries('proposal', 3, now, 'p');
      queue.proposals = {
        p0: {
          ...{ id: 'p0', agent: 'ops', project: 'portail', tool: 'github.comment', args: { number: 42 }, summary: 'Répondre' },
          ...{ preconditions: [], status: 'pending', createdAt: new Date(now - 60_000).toISOString() },
          expiresAt: new Date(now + 3_600_000).toISOString(),
        },
      };
    },
  });
  await menu(page);
  await goBack(page);
  await expect(page.getByRole('menu')).toHaveCount(0);

  await find(page, 'Toutes les demandes');
  const list = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await list.locator('[data-reference]').first().tap();
  await list.getByRole('radio', { name: /Refuser/ }).check();
  await list.getByRole('combobox', { name: 'Raison' }).selectOption('unneeded');
  await list.getByRole('button', { name: 'Refuser…' }).tap();
  const question = page.getByRole('alertdialog');
  await expect(question).toContainText('Inutile');
  await goBack(page);
  await expect(question).toHaveCount(0);
  await expect(list.getByRole('region', { name: 'Proposition' })).toBeVisible();
  await goBack(page);
  await expect(list.getByRole('region', { name: 'Proposition' })).toHaveCount(0);
  await expect(list.locator('[data-reference]')).toHaveCount(3);
  await goBack(page);
  await expect(list).toHaveCount(0);
  await leaves(page, 'Aujourd’hui');
});

test('the back button goes back from page to page, and leaves the app from its home', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await day(page, afternoon());
  await every(page);
  await subjects(page).getByRole('listitem').getByRole('button').first().tap();
  await expect(name(page)).toBeVisible();
  await goBack(page);
  await expect(name(page)).toHaveCount(0);
  await expect(subjects(page)).toBeVisible();
  await goBack(page);
  await expect(subjects(page)).toBeHidden();

  // A finger goes through the day between two views, a key does not.
  await page.keyboard.press('f');
  await expect(here(page)).toHaveText(/Le Chief/);
  await find(page, 'atelier');
  await expect(here(page)).toHaveText(/atelier/);
  await goBack(page);
  await expect(here(page)).toHaveText(/Le Chief/);
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});

test('a page opened from another space goes back to it', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await day(page, afternoon());
  await find(page, 'atelier');
  await find(page, 'Nora');
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(name(page)).toHaveCount(0);
  await expect(here(page)).toHaveText(/atelier/);
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});

test('the back button goes back in a result before it closes it', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const { dialog, panel, send } = await invitation(page);
  const message = panel.getByLabel('Message de review');
  await goBack(page);
  await expect(send).toHaveCount(0);
  await expect(message).toHaveValue('Peux-tu vérifier les droits ?');
  await goBack(page);
  await expect(message).toHaveCount(0);
  const field = dialog.getByRole('textbox', { name: 'Ce qui doit changer' });
  await dialog.getByText('Demander une correction').tap();
  await field.fill('Garde le filtre');
  await goBack(page);
  await expect(field).toHaveCount(0);
  await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
  await dialog.getByText('Demander une correction').tap();
  await expect(field).toHaveValue('Garde le filtre');
  await goBack(page);
  await goBack(page);
  await expect(dialog).toHaveCount(0);
  await expect(here(page)).toHaveText(/Affiner les droits/);
});

test('the back button waits for a lost publication before it closes the result', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const { dialog, peer } = await result(page);
  peer.flags.rejectedPatch = true;
  await dialog.getByText('Préparer la section Vérifications').tap();
  await dialog.getByRole('button', { name: 'Publier sur la PR' }).click();
  await dialog.getByRole('button', { name: 'Vérifier la publication' }).tap();
  const lost = dialog.getByRole('heading', { name: 'Publication non retrouvée' });
  await expect(lost).toBeVisible();
  await goBack(page);
  await expect(lost).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'Vérifier la publication' })).toBeVisible();
  await goBack(page);
  await expect(dialog).toHaveCount(0);
});

test('the back button goes back from a new order to the day, with what was typed', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true, {
    now,
    prepare: ({ factory }) =>
      void Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders: [order('export', 'reviewing', now, { title: 'Exporter' })] }),
  });
  const form = page.getByRole('form', { name: 'Nouveau travail' });
  const writes = page.getByRole('button', { name: 'Nouveau travail' });
  await writes.tap();
  await form.getByLabel('Demande').fill('Réparer la redirection');
  await goBack(page);
  await expect(form).toHaveCount(0);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
  await writes.tap();
  await expect(form.getByLabel('Demande')).toHaveValue('Réparer la redirection');
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
});

test('the back button closes the lists of the field, and keeps its text', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, false, { prepare: (chat) => seedMessages(chat, 2) });
  const field = page.getByRole('textbox', { name: 'Message au Chief' });
  for (let i = 0; i < 2; i++) {
    await page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }).tap();
    await expect(page.getByRole('option').first()).toBeVisible();
    await goBack(page);
    await expect(page.getByRole('option')).toHaveCount(0);
  }
  await field.tap();
  await page.keyboard.type('/');
  await expect(page.getByRole('option').first()).toBeVisible();
  await goBack(page);
  await expect(page.getByRole('option')).toHaveCount(0);
  await expect(field).toHaveValue('/');
  await leaves(page, 'Aujourd’hui');
});

test('what closes by its own button leaves nothing to go back to', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true);
  await page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }).tap();
  await page.getByRole('option').first().tap();
  await expect(page.getByRole('option')).toHaveCount(0);
  await visit(page, 'Aujourd’hui');
  await page.getByRole('button', { name: 'Chercher' }).tap();
  await page.getByRole('dialog').getByRole('button', { name: 'Fermer' }).tap();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await (await menu(page)).getByRole('menuitem', { name: 'Oublier cet ordinateur' }).tap();
  await confirm(page, 'Annuler');
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await leaves(page, 'Aujourd’hui');
});

test('a link to an order keeps the way back from an agent and from another order, while the bar leads to the day', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const dark = order('dark', 'building', now, { title: 'Thème sombre', threadId: 't-dark' });
  const exporter = order('export', 'building', now, { title: 'Exporter', threadId: 't-export' });
  await day(page, {
    today: true,
    asks: [],
    subjects: [
      { ...search, said: 'Regarde `dark` avant de fusionner.' },
      { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'Dépend de `dark`.' },
    ],
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [dark, exporter] });
    },
  });

  // From an agent page -> link to an order -> Back returns to the agent -> Back returns to the day.
  await find(page, 'Nora');
  await expect(name(page)).toHaveText('Nora');
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // From an order -> link to another order -> Back returns to the first order -> Back returns to the day.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await page.getByRole('button', { name: 'Échange', exact: true }).tap();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // Opening from the bar while on another order still leads to the day at once.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await page.locator('nav [data-tab=others]').tap();
  await page.getByRole('dialog', { name: 'Travaux ouverts' }).getByRole('button', { name: /^Thème sombre/ }).tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});

test('order and agent links never pile up trail entries, drop closed tabs, survive new work and agent detours, and keep search origin', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const dark = order('dark', 'building', now, { title: 'Thème sombre', threadId: 't-dark' });
  const exporter = order('export', 'building', now, { title: 'Exporter', threadId: 't-export' });
  await day(page, {
    today: true,
    asks: [],
    subjects: [
      { ...search, said: 'Regarde `dark` avant de fusionner.' },
      { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'Dépend de `dark`.' },
      { ...portal, id: 't-dark', agent: 'Zora', slug: 'dark', state: 'working', said: 'Voir `t2` et `export`.' },
    ],
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [dark, exporter] });
    },
  });

  // H2: agent <-> order round trips never accumulate duplicate Chief entries.
  await find(page, 'Nora');
  await expect(name(page)).toHaveText('Nora');
  for (let i = 0; i < 3; i++) {
    await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
    await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
    if (i === 2) break;
    const talk = page.getByRole('button', { name: 'Échange', exact: true });
    if (await talk.isVisible()) await talk.tap();
    await page.getByRole('link', { name: /Nora|t2/ }).first().tap();
    await expect(name(page)).toHaveText('Nora');
  }
  await expect.poll(() => page.evaluate(() => history.state?.entries ?? 0)).toBeLessThanOrEqual(3);
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // M1a: X -> link Y -> Nouveau travail -> Back leaves no dead press.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await page.getByRole('button', { name: 'Échange', exact: true }).tap();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await page.locator('nav [data-part=new-work]').tap();
  await expect(page.getByRole('form', { name: 'Nouveau travail' })).toBeVisible();
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  const openTalk = async () => {
    const talk = page.getByRole('button', { name: 'Échange', exact: true });
    if (await talk.isVisible()) await talk.tap();
  };

  // M1b: X -> link Y -> agent -> close agent keeps X on the next Back.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await openTalk();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await openTalk();
  await page.getByRole('link', { name: /Nora|t2/ }).first().tap();
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // M2: closing X from the bar drops X from the trail so Back does not reopen a closed order.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await openTalk();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await page.locator('nav [data-tab=others]').tap();
  await page.getByRole('dialog', { name: 'Travaux ouverts' }).getByRole('button', { name: /Fermer l’onglet Exporter/ }).tap();
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // L5: opening an in-hand order via search from another order returns to that order on Back.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await find(page, 'Thème sombre');
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});

/** Dispatches the predictive back event that `Back.kt` sends to the WebView on Android 14+. */
async function backEvent(
  page: Page,
  detail: { phase: 'start' | 'progress'; progress: number; edge?: 1 | -1; y?: number } | { phase: 'cancel' | 'commit' },
) {
  await page.evaluate((d) => {
    window.dispatchEvent(new CustomEvent('fleet:back', { detail: d }));
  }, detail);
}

/** Completes a predictive back gesture the way `Back.kt` does: commit event, then `history.back()`. */
async function commitBack(page: Page) {
  await page.evaluate(async () => {
    await new Promise((told) => setTimeout(told, 250));
    window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'commit' } }));
    const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
    history.back();
    await moved;
  });
}

test.describe('predictive back gesture', () => {
  test.use({ reducedMotion: 'no-preference' });

  test('mid-gesture scales leaving page, isolates both layers, shades with its own box, keeps bar still, and never double-mounts', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    await page.locator('[data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    const barBefore = await page.locator('nav[data-part=thumb]').boundingBox();
    expect(barBefore).not.toBeNull();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await expect(page.locator('[data-back-shade]')).toBeAttached();
    expect(await page.locator('[data-back-shade]').evaluate((el) => parseFloat(getComputedStyle(el).opacity))).toBe(0);

    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    const state = await page.evaluate(() => {
      const split = document.querySelector<HTMLElement>('[data-part=split]')!;
      const front = document.querySelector<HTMLElement>('[data-layer=front]')!;
      const under = document.querySelector<HTMLElement>('[data-layer=under]')!;
      const shade = document.querySelector<HTMLElement>('[data-back-shade]')!;
      const bar = document.querySelector<HTMLElement>('nav[data-part=thumb]')!;
      const fs = getComputedStyle(front);
      const us = getComputedStyle(under);
      const ss = getComputedStyle(shade);
      return {
        leaving: split.hasAttribute('data-leaving'),
        frontId: front.id,
        frontOpacity: parseFloat(fs.opacity),
        frontTransform: fs.transform,
        frontIsolation: fs.isolation,
        frontRadius: parseFloat(fs.borderRadius),
        underId: under.id,
        underIsolation: us.isolation,
        underInert: under.inert,
        underVisible: under.getBoundingClientRect().height > 100,
        dayCount: document.querySelectorAll('[data-part=day]').length,
        shadeParent: shade.parentElement === split,
        shadeOpacity: parseFloat(ss.opacity),
        splitBottom: Math.round(split.getBoundingClientRect().bottom),
        barTop: Math.round(bar.getBoundingClientRect().top),
      };
    });

    expect(state.leaving).toBe(true);
    expect(state.frontId).toBe('order-pane');
    expect(state.frontOpacity).toBe(1);
    expect(state.frontTransform).not.toBe('none');
    expect(state.frontIsolation).toBe('isolate');
    expect(state.frontRadius).toBeGreaterThan(0);
    expect(state.underId).toBe('day-pane');
    expect(state.underIsolation).toBe('isolate');
    expect(state.underInert).toBe(true);
    expect(state.underVisible).toBe(true);
    expect(state.dayCount).toBe(1);
    expect(state.shadeParent).toBe(true);
    expect(state.shadeOpacity).toBeGreaterThan(0);
    expect(state.shadeOpacity).toBeLessThan(1);
    expect(state.splitBottom).toBeLessThanOrEqual(state.barTop + 1);

    const barDuring = await page.locator('nav[data-part=thumb]').boundingBox();
    expect(barDuring).toEqual(barBefore);

    await backEvent(page, { phase: 'progress', progress: 1, edge: 1, y: 300 });
    expect(await page.locator('[data-back-shade]').evaluate((el) => parseFloat(getComputedStyle(el).opacity))).toBe(0);

    await backEvent(page, { phase: 'cancel' });
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
  });

  test('a finger that rests at the edge selects no text, and selects it elsewhere', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, { ...afternoon(), today: true });
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    /** Whether the page lets a text be selected while one finger stays at `x`. */
    const selects = (x: number, of = 'h1') =>
      page.evaluate(([x, of]) => {
        const el = document.querySelector(of as string)!;
        const touch = new Touch({ identifier: 1, target: el, clientX: x as number, clientY: 300 });
        el.dispatchEvent(new TouchEvent('touchstart', { bubbles: true, touches: [touch], changedTouches: [touch] }));
        const held = el.dispatchEvent(new Event('selectstart', { bubbles: true, cancelable: true }));
        el.dispatchEvent(new TouchEvent('touchend', { bubbles: true, changedTouches: [touch] }));
        return held && el.dispatchEvent(new Event('selectstart', { bubbles: true, cancelable: true }));
      }, [x, of] as const);
    const wide = page.viewportSize()!.width;
    expect(await selects(4)).toBe(false);
    expect(await selects(wide - 4)).toBe(false);
    expect(await selects(wide / 2)).toBe(true);
    expect(await selects(4, 'textarea')).toBe(true);
  });

  test('a gesture whose end is lost goes back to its place at the next touch', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, { ...afternoon(), today: true });
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    const entries = await page.evaluate(() => history.state?.entries ?? 0);
    const front = page.locator('[data-layer=front]');

    await page.evaluate(() => {
      const touched = new PointerEvent('pointerdown', { bubbles: true });
      const gesture = (phase: string, progress: number) => dispatchEvent(new CustomEvent('fleet:back', { detail: { phase, progress, edge: 1, y: 260 } }));
      return new Promise<void>((done) => setTimeout(() => {
        gesture('start', 0);
        gesture('progress', 0.5);
        document.body.dispatchEvent(touched);
        done();
      }, 50));
    });
    await expect(front).toHaveCount(1);

    // What the owner saw under the finger stays there until it is pressed.
    const moved = () => front.evaluate((el) => (el as HTMLElement).style.transform);
    await page.evaluate(() => document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })));
    expect(await moved()).toContain('scale');

    await page.getByRole('textbox', { name: /Message direct à Nora/ }).tap();
    await expect(front).toHaveCount(0);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(page.getByRole('textbox', { name: /Message direct à Nora/ })).toBeFocused();
    expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(entries);

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 260 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 260 });
    await expect(front).toHaveCount(1);
    await commitBack(page);
    await expect(name(page)).toHaveCount(0);
  });

  test('an abandoned gesture changes neither page, history, focus, lamps nor drafts', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, { ...afternoon(), today: true });
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');

    const field = page.getByRole('textbox', { name: /Message direct à Nora/ });
    await field.tap();
    await field.fill('Brouillon à garder intact');
    await expect(field).toBeFocused();

    const before = await page.evaluate(() => ({
      entries: history.state?.entries ?? 0,
      lit: document.querySelector('nav [data-lit] [data-tab]')?.getAttribute('data-tab'),
      calls: [...document.querySelectorAll('nav [data-calls]')].map((el) => el.querySelector('[data-tab]')?.getAttribute('data-tab')),
    }));

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 260 });
    await backEvent(page, { phase: 'progress', progress: 0.35, edge: 1, y: 260 });
    await expect(page.locator('[data-layer=front]')).toBeAttached();
    await expect(page.locator('[data-layer=under]')).toBeAttached();

    await backEvent(page, { phase: 'cancel' });
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(page.locator('[data-layer=front]')).toHaveCount(0);
    await expect(page.locator('[data-layer=under]')).toHaveCount(0);

    await expect(name(page)).toHaveText('Nora');
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('Brouillon à garder intact');
    const after = await page.evaluate(() => ({
      entries: history.state?.entries ?? 0,
      lit: document.querySelector('nav [data-lit] [data-tab]')?.getAttribute('data-tab'),
      calls: [...document.querySelectorAll('nav [data-calls]')].map((el) => el.querySelector('[data-tab]')?.getAttribute('data-tab')),
    }));
    expect(after).toEqual(before);
  });

  test('a committed gesture goes back cleanly and preserves drafts when returning', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, { ...afternoon(), today: true });
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');

    const field = page.getByRole('textbox', { name: /Message direct à Nora/ });
    await field.tap();
    await field.fill('Garde ce brouillon au retour');

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 280 });
    await commitBack(page);

    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);

    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await expect(page.getByRole('textbox', { name: /Message direct à Nora/ })).toHaveValue('Garde ce brouillon au retour');
  });

  test('non-warm returns slide over plain ground while warm returns show the live page behind', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const dark = order('dark', 'building', now, { title: 'Thème sombre', threadId: 't-dark' });
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [
        { ...search, said: 'Regarde `dark` avant de fusionner.' },
        { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'Dépend de `dark`.' },
      ],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [dark, exporter] });
      },
    });

    // Agent -> link to Order -> non-warm behind page slides over plain ground without building Agent at start, then lands on Agent.
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 260 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 260 });
    await expect(page.locator('[data-layer=front]')).toBeAttached();
    await expect(page.locator('[data-layer=under]')).toHaveCount(0);
    await commitBack(page);
    await expect(name(page)).toHaveText('Nora');
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);

    // Back from Agent to Aujourd'hui (warm behind page).
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 260 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 260 });
    await expect(page.locator('[data-layer=under]')).toContainText('Quatre travaux t’attendent');
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Order A -> link to Order B -> non-warm behind order slides over plain ground and cancels cleanly.
    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
    await page.getByRole('button', { name: 'Échange', exact: true }).tap();
    await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 260 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 260 });
    await expect(page.locator('[data-layer=front]')).toBeAttached();
    await expect(page.locator('[data-layer=under]')).toHaveCount(0);
    await backEvent(page, { phase: 'cancel' });
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);

    // Machine -> Order (non-warm plain ground) -> commit -> Machine -> mid-gesture shows warm Aujourd'hui behind Machine.
    await commitBack(page);
    await commitBack(page);
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await (await menu(page)).getByRole('menuitem', { name: /^atelier/ }).tap();
    await expect(page.getByRole('heading', { level: 1, name: 'atelier' })).toBeVisible();
    await page.locator('[data-part=machine] [data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 260 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 260 });
    await expect(page.locator('[data-layer=front]')).toBeAttached();
    await expect(page.locator('[data-layer=under]')).toHaveCount(0);
    await commitBack(page);
    await expect(page.getByRole('heading', { level: 1, name: 'atelier' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 260 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 260 });
    await expect(page.locator('[data-layer=under]')).toContainText('Quatre travaux t’attendent');
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('sheets drop 72 px and hung menus go pale, cancelling cleanly or closing on commit', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    // Bottom sheet menu (tools menu on phone) drops down 72 px.
    await menu(page);
    const sheetMenu = page.locator('.picker-list.rises');
    await expect(sheetMenu).toBeVisible();
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    const drop = await sheetMenu.evaluate((el) => parseFloat(getComputedStyle(el).translate.split(' ').at(-1) ?? '0'));
    expect(drop).toBeCloseTo(36, 0);
    await backEvent(page, { phase: 'cancel' });
    await expect.poll(() => sheetMenu.evaluate((el) => getComputedStyle(el).translate)).toBe('none');
    await expect(sheetMenu).toBeVisible();
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.6, edge: 1, y: 300 });
    await commitBack(page);
    await expect(page.getByRole('menu')).toHaveCount(0);

    // Hung row menu (long press) fades to half opacity.
    const row = page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first();
    const box = (await row.boundingBox())!;
    const hand = await finger(page);
    await hand.down({ x: box.x + box.width / 2, y: box.y + box.height / 2 });
    const hungMenu = page.locator('.picker-list.hung');
    await expect(hungMenu).toBeVisible();
    await hand.up();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    expect(await hungMenu.evaluate((el) => parseFloat(getComputedStyle(el).opacity))).toBeCloseTo(0.75, 2);
    await backEvent(page, { phase: 'cancel' });
    await expect.poll(() => hungMenu.evaluate((el) => parseFloat(getComputedStyle(el).opacity))).toBeCloseTo(1, 2);
    await expect(hungMenu).toBeVisible();
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.6, edge: 1, y: 300 });
    await commitBack(page);
    await expect(hungMenu).toHaveCount(0);
  });

  test('reduced motion skips glide and shade and still performs back on commit', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(page.locator('[data-layer=front]')).toHaveCount(0);
    await expect(page.locator('#order-pane')).toHaveCSS('transform', 'none');

    await backEvent(page, { phase: 'cancel' });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.6, edge: 1, y: 300 });
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('peeking at Aujourd’hui behind a PR sheet keeps the live decision card and its draft intact on cancel', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await open(page, undefined, true, true, { now });
    const decision = page.locator('[data-part=day] [data-part=ask-decision]');
    await expect(decision).toBeVisible();
    const field = decision.locator('textarea').first();
    const hadField = await field.isVisible();
    if (hadField) {
      await field.tap();
      await field.fill('Précision gardée');
    } else {
      await decision.getByRole('radio').first().check();
    }
    await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    await expect(page.locator('[data-layer=front]')).toBeAttached();
    await expect(page.locator('[data-layer=under]')).toBeAttached();
    await expect(page.locator('[data-layer=under] [data-part=ask-decision]')).toBeVisible();

    await backEvent(page, { phase: 'cancel' });
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(here(page)).toHaveText(/^Affiner les droits/);

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.6, edge: 1, y: 280 });
    await commitBack(page);
    await expect(decision).toBeVisible();
    if (hadField) await expect(field).toHaveValue('Précision gardée');
    else await expect(decision.getByRole('radio').first()).toBeChecked();
  });

  test('H1: commit keeps page behind mounted until popstate, never flashes leaving page, mounts once, and suppresses arrive()', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    await page.locator('[data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    // Count mounts of `[data-part=day]` inside `#day-pane` from gesture start through popstate.
    await page.evaluate(() => {
      const w = window as unknown as { dayMounts: number; dayEl: Element | null };
      w.dayMounts = 0;
      w.dayEl = document.querySelector('[data-part=day]');
      const pane = document.getElementById('day-pane')!;
      new MutationObserver(() => {
        const nowEl = pane.querySelector('[data-part=day]');
        if (nowEl && nowEl !== w.dayEl) {
          w.dayMounts++;
          w.dayEl = nowEl;
        }
      }).observe(pane, { childList: true });
    });

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 300 });

    // Send commit WITHOUT history.back() yet, and wait 3 real animation frames to expose any gap.
    await backEvent(page, { phase: 'commit' });
    const between = await page.evaluate(async () => {
      for (let i = 0; i < 3; i++) await new Promise((r) => requestAnimationFrame(r));
      const dayEl = document.querySelector<HTMLElement>('[data-part=day]');
      const front = document.getElementById('order-pane')!;
      const leave = document.querySelector<HTMLElement>('[data-back-leave]');
      return {
        dayVisible: !!dayEl && dayEl.getBoundingClientRect().height > 100 && getComputedStyle(dayEl).visibility === 'visible' && parseFloat(getComputedStyle(dayEl).opacity) > 0.5,
        frontVisible: getComputedStyle(front).visibility !== 'hidden' && getComputedStyle(front).display !== 'none',
        leaveAttached: !!leave,
      };
    });
    expect(between.leaveAttached).toBe(true);
    expect(between.dayVisible).toBe(true);
    expect(between.frontVisible).toBe(false);

    // Now deliver popstate (as WebView.goBack() does after evaluateJavascript callback) and check arrive() + mount count.
    const after = await page.evaluate(async () => {
      const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
      history.back();
      await moved;
      await new Promise((r) => requestAnimationFrame(r));
      const pane = document.getElementById('day-pane')!;
      const anims = pane.getAnimations().map((a) => ({
        state: a.playState,
        effect: a.effect instanceof KeyframeEffect ? a.effect.getKeyframes() : [],
      }));
      const w = window as unknown as { dayMounts: number };
      return { dayMounts: w.dayMounts, anims };
    });
    expect(after.dayMounts).toBeLessThanOrEqual(1);
    expect(after.anims).toEqual([]);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
  });

  test('M3: wide screen (>= 1200 px) with columns starts no peek and keeps scroll intact', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await pocket(page);
    await day(page, afternoon());
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');

    const beforeScroll = await page.locator('main').evaluate((el) => el.scrollTop);
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(page.locator('[data-layer=front]')).toHaveCount(0);
    await expect(page.locator('[data-layer=under]')).toHaveCount(0);
    await backEvent(page, { phase: 'cancel' });
    expect(await page.locator('main').evaluate((el) => el.scrollTop)).toBe(beforeScroll);
  });

  test('M4: sideways phone shows behind page with Chief beside it at the exact arriving width', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 780, height: 360 });
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 180 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 180 });
    const during = await page.evaluate(() => {
      const dayRect = document.getElementById('day-pane')!.getBoundingClientRect();
      const chiefRect = document.getElementById('main-pane')!.getBoundingClientRect();
      return { dayWidth: dayRect.width, dayRight: dayRect.right, chiefLeft: chiefRect.left, chiefWidth: chiefRect.width };
    });
    expect(during.chiefWidth).toBeGreaterThan(200);
    expect(during.chiefLeft).toBeGreaterThanOrEqual(during.dayRight - 2);

    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    const afterWidth = await page.locator('#day-pane').evaluate((el) => el.getBoundingClientRect().width);
    expect(Math.abs(during.dayWidth - afterWidth)).toBeLessThanOrEqual(1);
  });

  test('M5: cloned radio buttons in Snapshot and exit picture carry no name and never untick the original', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await open(page, undefined, true, true, { now });
    const radio = page.locator('[data-part=day] [data-part=ask-decision]').getByRole('radio').first();
    await radio.check();
    await expect(radio).toBeChecked();
    await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
    await expect.poll(() => page.evaluate(() => history.state?.entries ?? 0)).toBe(1);

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    expect(await page.locator('[data-layer=under] input[name]').count()).toBe(0);
    await expect(page.locator('[data-layer=under] [data-part=ask-decision] input[type=radio]').first()).toBeChecked();

    await backEvent(page, { phase: 'commit' });
    expect(await page.locator('[data-back-leave] [name]').count()).toBe(0);
    await page.evaluate(async () => {
      const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
      history.back();
      await moved;
    });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(radio).toBeChecked();
  });

  test('M6: opening a dialog or receiving fleet:day during a gesture ends the gesture cleanly first', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    // Case a: dialog opens mid-gesture -> gesture aborts cleanly, Back closes the dialog without flying Exporter.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    await expect(page.locator('[data-back-shade]')).toBeAttached();
    await page.keyboard.press('Control+k');
    await expect(page.getByRole('dialog', { name: 'Chercher' })).toBeVisible();
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(page.locator('[data-layer=front]')).toHaveCount(0);
    await goBack(page);
    await expect(page.getByRole('dialog', { name: 'Chercher' })).toHaveCount(0);
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    // Case b: fleet:day arrives mid-gesture -> gesture aborts cleanly and Aujourd'hui is live (not inert, no shade).
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    await expect(page.locator('[data-back-shade]')).toBeAttached();
    await page.evaluate(() => window.dispatchEvent(new Event('fleet:day')));
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(page.locator('[data-layer=under]')).toHaveCount(0);
    expect(await page.locator('#day-pane').evaluate((el) => (el as HTMLElement).inert)).toBe(false);
    expect(await page.locator('[data-part=day]').evaluate((el) => (el as HTMLElement).inert)).toBe(false);
  });

  test('settled space (« Ce qu’il fait pour toi ») works both leaving and behind the gesture', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, {
      today: true,
      asks: [],
      subjects: [search],
      decided: { proposals: 0, items: [] },
    });

    await find(page, 'Ce qu’il fait pour toi');
    await expect(page.locator('[data-part=chief-page]')).toBeVisible();

    // Leaving settled -> Aujourd'hui behind.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    await expect(page.locator('[data-layer=front]')).toHaveAttribute('data-part', 'chief-page');
    await expect(page.locator('[data-layer=under]')).toHaveAttribute('data-part', 'day');
    await backEvent(page, { phase: 'cancel' });
    await expect(page.locator('[data-part=chief-page]')).toBeVisible();

    // From settled -> open agent -> swipe back shows settled behind agent -> commit returns to settled.
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    await expect(page.locator('[data-layer=under] [data-part=chief-page]')).toBeVisible();
    await commitBack(page);
    await expect(page.locator('[data-part=chief-page]')).toBeVisible();

    // Commit back from settled -> Aujourd'hui.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 280 });
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('LOW: NaN y does not break transform and returning row does not jump the day list', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const manyOrders = Array.from({ length: 14 }, (_, i) =>
      order(`ord-${i}`, i === 0 ? 'ready' : 'building', now - i * 60_000, {
        title: `Travail numéro ${i + 1}`,
        threadId: `t-ord-${i}`,
      }),
    );
    await day(page, {
      today: true,
      asks: [],
      subjects: manyOrders.map((_, i) => ({
        ...portal,
        id: `t-ord-${i}`,
        agent: `Iris${i}`,
        slug: `ord-${i}`,
        state: 'working',
        said: 'En cours.',
      })),
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: manyOrders });
      },
    });

    // Unfold all rows if collapsed and scroll so a row sits partially near the bottom edge.
    const unfold = page.locator('[data-part=day] button', { hasText: /autres/ });
    if (await unfold.count()) await unfold.first().tap();
    const row = page.locator('[data-part=day] [data-work]').filter({ hasText: 'Travail numéro 9' }).getByRole('button').first();
    await row.evaluate((el) => {
      const scroller = el.closest('[data-part=day]')!;
      const top = el.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
      // Place the row so its bottom extends ~25 px past the scroller bottom: `scrollIntoView({ block: 'nearest' })` would jump ~25 px.
      scroller.scrollTop = Math.max(40, top - scroller.clientHeight + 20);
    });
    const scrollBefore = await page.locator('[data-part=day]').evaluate((el) => el.scrollTop);
    expect(scrollBefore).toBeGreaterThan(20);
    await row.evaluate((el) => {
      (el as HTMLElement).focus({ preventScroll: true });
      (el as HTMLElement).click();
    });
    await expect(page.getByRole('heading', { level: 1, name: 'Travail numéro 9' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: Number.NaN });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: Number.NaN });
    const transform = await page.locator('[data-layer=front]').evaluate((el) => el.style.transform);
    expect(transform).not.toContain('NaN');
    expect(transform).toContain('scale(0.95)');

    const scrollDuring = await page.locator('[data-part=day]').evaluate((el) => el.scrollTop);
    expect(Math.abs(scrollDuring - scrollBefore)).toBeLessThanOrEqual(2);
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    const scrollAfter = await page.locator('[data-part=day]').evaluate((el) => el.scrollTop);
    expect(Math.abs(scrollAfter - scrollDuring)).toBeLessThanOrEqual(2);
  });

  test('H1 & M1: hidden Chief pane is inert on phone, never warm on desktop, and Ctrl+. never stops a hidden Chief reply', { tag: '@flow' }, async ({ page }) => {
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    const setup = async (phone: boolean) => {
      if (phone) {
        await page.setViewportSize({ width: 360, height: 780 });
        await pocket(page);
      } else {
        await page.setViewportSize({ width: 1024, height: 768 });
      }
      const rig = await day(page, {
        today: true,
        asks: [],
        subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
        prepare(chat) {
          seedMessages(chat, 2);
          Object.assign(chat.turns[1], { state: 'pending', reply: null, finished: null });
          Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
        },
      });
      await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().click();
      await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
      return rig;
    };

    // Phone with Android bridge: warm strip is active, #main-pane is completely inert (out of Tab and a11y), and Ctrl+. does not stop Chief.
    const phoneRig = await setup(true);
    expect(await page.locator('#main-pane').evaluate((el) => (el as HTMLElement).inert)).toBe(true);
    const snap = await page.locator('body').ariaSnapshot();
    expect(snap).not.toContain('Conversation avec Fleet');
    const stopsBefore = phoneRig.calls.filter((c) => c.stop).length;
    await page.keyboard.press('Control+.');
    await page.waitForTimeout(300);
    expect(phoneRig.calls.filter((c) => c.stop).length).toBe(stopsBefore);
    expect(phoneRig.chat.turns[1].state).toBe('pending');
  });

  test('H1 & M1 on desktop: narrow desktop (1024 px) keeps no warm pages and Ctrl+. on an order never stops Chief', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1024, height: 768 });
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    const rig = await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        seedMessages(chat, 2);
        Object.assign(chat.turns[1], { state: 'pending', reply: null, finished: null });
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });
    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().click();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    expect(await page.locator('[data-part=workspace]').getAttribute('data-warm-day')).toBeNull();
    expect(await page.locator('[data-part=day]').count()).toBe(0);
    const stopsBefore = rig.calls.filter((c) => c.stop).length;
    await page.keyboard.press('Control+.');
    await page.waitForTimeout(300);
    expect(rig.calls.filter((c) => c.stop).length).toBe(stopsBefore);
    expect(rig.chat.turns[1].state).toBe('pending');
  });

  test('M2: upright phone keeps the Chief strip at full height behind the gesture with container-type inline-size', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });
    const restHeight = await page.locator('#main-pane').evaluate((el) => Math.round(el.getBoundingClientRect().height));
    expect(restHeight).toBeGreaterThan(60);

    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.6, edge: 1, y: 300 });
    const held = await page.locator('#main-pane').evaluate((el) => ({
      height: Math.round(el.getBoundingClientRect().height),
      ct: getComputedStyle(el).containerType,
      exchangeBtn: !!el.querySelector('[data-part=open-exchange]'),
    }));
    expect(held.ct).toBe('inline-size');
    expect(Math.abs(held.height - restHeight)).toBeLessThanOrEqual(2);
    expect(held.exchangeBtn).toBe(true);
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('M3 & M4: exit picture preserves data-part, layout, and scroll across order->project, project->day, settled->day, machine->day', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter les factures', project: 'portail', threadId: 't-export' });
    const many = [
      exporter,
      ...Array.from({ length: 19 }, (_, i) => order(`ord-${i}`, 'building', now - i * 1000, { title: `Travail ${i}`, project: 'portail', threadId: `t-ord-${i}` })),
    ];
    await page.addInitScript(() => {
      const orig = Element.prototype.animate;
      Element.prototype.animate = function (...args) {
        const anim = orig.apply(this, args);
        if (this.matches('[data-back-leave], [data-part=back-leave]')) {
          anim.pause();
          anim.currentTime = 0;
        }
        return anim;
      };
    });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      decided: { proposals: 0, items: [] },
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: many });
      },
    });

    const checkExitPicture = async (expectedPart: string, expectPlainGround: boolean) => {
      await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
      await backEvent(page, { phase: 'progress', progress: 0.3, edge: 1, y: 300 });
      const before = await page.evaluate(() => {
        const front = document.querySelector<HTMLElement>('[data-layer=front]')!;
        const underCount = document.querySelectorAll('[data-layer=under]').length;
        const h1 = front.querySelector('h1');
        const h1Top = h1 ? Math.round(h1.getBoundingClientRect().top) : null;
        const scroller = front.matches('.scroller') ? front : front.querySelector<HTMLElement>('.scroller');
        const part = front.dataset.part ?? scroller?.dataset.part;
        return { part, h1Top, underCount, scrollTop: Math.round(scroller?.scrollTop ?? 0) };
      });
      expect(before.part).toBe(expectedPart);
      if (expectPlainGround) expect(before.underCount).toBe(0);
      else expect(before.underCount).toBe(1);

      await backEvent(page, { phase: 'commit' });
      const pic = await page.evaluate(() => {
        const leave = document.querySelector<HTMLElement>('[data-back-leave]');
        if (!leave) return null;
        const h1 = leave.querySelector('h1');
        const scroller = leave.matches('.scroller') ? leave : leave.querySelector<HTMLElement>('.scroller');
        return {
          part: leave.dataset.part ?? scroller?.dataset.part,
          h1Top: h1 ? Math.round(h1.getBoundingClientRect().top) : null,
          scrollTop: Math.round(scroller?.scrollTop ?? 0),
        };
      });
      expect(pic).not.toBeNull();
      expect(pic!.part).toBe(expectedPart);
      expect(Math.abs((pic!.h1Top ?? 0) - (before.h1Top ?? 0))).toBeLessThanOrEqual(2);
      expect(Math.abs(pic!.scrollTop - before.scrollTop)).toBeLessThanOrEqual(2);

      await page.evaluate(async () => {
        const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
        history.back();
        await moved;
        document.querySelectorAll('[data-back-leave]').forEach((el) => el.getAnimations().forEach((a) => a.finish()));
      });
    };

    // 1. order -> project (non-warm plain ground + preserves data-part="sheet")
    await page.locator('[data-project-link=portail]').tap();
    await expect(page.locator('[data-part=project]')).toBeVisible();
    await page.locator('[data-part=project] [data-item]').filter({ hasText: 'Exporter les factures' }).first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.locator('[data-part=sheet]').evaluate((el) => (el.scrollTop = 24));
    await checkExitPicture('sheet', true);
    await expect(page.locator('[data-part=project]')).toBeVisible();

    // 2. project -> day (warm day reveal + preserves data-part="project")
    await checkExitPicture('project', false);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // 3. settled (« Ce qu'il fait pour toi ») -> day (warm + preserves data-part="chief-page")
    await find(page, 'Ce qu’il fait pour toi');
    await expect(page.locator('[data-part=chief-page]')).toBeVisible();
    await checkExitPicture('chief-page', false);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // 4. machine -> day (warm + preserves data-part="machine")
    await (await menu(page)).getByRole('menuitem', { name: /^atelier/ }).tap();
    await expect(page.locator('[data-part=machine]')).toBeVisible();
    await checkExitPicture('machine', false);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('Chief beside (#520): exchange gesture shows day behind, and agent opened from exchange shows exchange behind', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, { ...afternoon(), today: true });

    // Open phone Échange from Aujourd'hui.
    const workspace = page.locator('#main-pane [data-part=workspace]');
    await page.locator('[data-part=open-exchange]').tap();
    await expect(workspace).toHaveAttribute('data-exchange', 'true');

    // Swiping back from Échange shows #main-pane in front and #day-pane behind.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    expect(await page.locator('[data-layer=front]').evaluate((el) => el.id)).toBe('main-pane');
    expect(await page.locator('[data-layer=under]').evaluate((el) => el.id)).toBe('day-pane');
    await backEvent(page, { phase: 'cancel' });
    await expect(workspace).toHaveAttribute('data-exchange', 'true');

    // Open an agent from Échange -> swiping back shows Échange (#main-pane), NOT Aujourd'hui alone.
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    expect(await page.locator('[data-layer=under]').evaluate((el) => el.id)).toBe('main-pane');
    await commitBack(page);
    await expect(workspace).toHaveAttribute('data-exchange', 'true');

    // Commit back from Échange returns cleanly to Aujourd'hui.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 300 });
    await commitBack(page);
    await expect(workspace).not.toHaveAttribute('data-exchange', 'true');
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('LOW: agent->project by gesture keeps focus and popstate arriving at 800 ms never flashes the left page', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [
        search,
        { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' },
      ],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    // 1. Agent -> Project by gesture keeps focus inside Project (not body).
    await page.locator('[data-project-link=portail]').tap();
    await expect(page.locator('[data-part=project]')).toBeVisible();
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 300 });
    await commitBack(page);
    await expect(page.locator('[data-part=project]')).toBeVisible();
    const focusedInProject = await page.evaluate(() => !!document.activeElement?.closest('[data-part=project]'));
    expect(focusedInProject).toBe(true);

    // 2. Late popstate (800 ms after commit) does not flash the left page back before popstate arrives.
    await visit(page, 'Aujourd’hui');
    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 300 });
    await backEvent(page, { phase: 'commit' });
    await page.waitForTimeout(800);
    const at800 = await page.evaluate(() => {
      const front = document.getElementById('order-pane')!;
      return getComputedStyle(front).visibility;
    });
    expect(at800).toBe('hidden');
    const anims = await page.evaluate(async () => {
      const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
      history.back();
      await moved;
      await new Promise((r) => requestAnimationFrame(r));
      return document.getElementById('day-pane')!.getAnimations().length;
    });
    expect(anims).toBe(0);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('M5: with motion on and Android bridge active, Tab stays out of warm hidden panes and Ctrl+. from an agent page never stops Chief', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter', project: 'portail', threadId: 't-export' });
    const rig = await day(page, {
      today: true,
      asks: [],
      subjects: [
        search,
        { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' },
      ],
      prepare(chat) {
        seedMessages(chat, 2);
        Object.assign(chat.turns[1], { state: 'pending', reply: null, finished: null });
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    // 1. On an order page, Tab never lands inside the warm hidden #day-pane or #main-pane.
    await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
    expect(await page.locator('#main-pane [data-part=workspace]').getAttribute('data-warm-day')).toBe('strip');
    for (let i = 0; i < 12; i++) {
      await page.keyboard.press('Tab');
      const hiddenHit = await page.evaluate(() => !!document.activeElement?.closest('#day-pane, #main-pane'));
      expect(hiddenHit).toBe(false);
    }

    // 2. Return to Aujourd'hui and open an agent page: warm strip is active, #main-pane & #day-pane are inert/aria-hidden, Tab skips them, and Ctrl+. does not stop Chief.
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    expect(await page.locator('#main-pane [data-part=workspace]').getAttribute('data-warm-day')).toBe('strip');
    expect(await page.locator('#main-pane').evaluate((el) => (el as HTMLElement).inert)).toBe(true);
    expect(await page.locator('#day-pane').evaluate((el) => (el as HTMLElement).inert)).toBe(true);
    for (let i = 0; i < 12; i++) {
      await page.keyboard.press('Tab');
      const hiddenHit = await page.evaluate(() => !!document.activeElement?.closest('#day-pane, #main-pane'));
      expect(hiddenHit).toBe(false);
    }
    const stopsBefore = rig.calls.filter((c) => c.stop).length;
    await page.keyboard.press('Control+.');
    await page.waitForTimeout(300);
    expect(rig.calls.filter((c) => c.stop).length).toBe(stopsBefore);
    expect(rig.chat.turns[1].state).toBe('pending');
  });

  test('evening sheet (« Ce soir ») handles back gesture with an order over it and returning to Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).tap();
    const evening = page.locator('[data-part=evening]');
    await expect(evening).toBeVisible();

    // Open an order from Ce soir.
    await evening.locator('[data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    // Swipe back from the order over Ce soir: front slides, cancel keeps order, commit returns cleanly to Ce soir.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    await expect(page.locator('[data-layer=front]')).toBeAttached();
    await backEvent(page, { phase: 'cancel' });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 280 });
    await commitBack(page);
    await expect(evening).toBeVisible();

    // Swipe back from Ce soir -> warm Aujourd'hui shows behind it; cancel keeps Ce soir, commit returns to Aujourd'hui.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    await expect(page.locator('[data-layer=front]')).toHaveAttribute('data-part', 'evening');
    await expect(page.locator('[data-layer=under]')).toHaveAttribute('data-part', 'day');
    await backEvent(page, { phase: 'cancel' });
    await expect(evening).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 280 });
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('lone PR sheet opened from Aujourd’hui slides back cleanly to Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const rig = await open(
      page,
      (board) => {
        personal(board);
        board.prs!.groups = [
          {
            key: 'feedback',
            items: [
              {
                repo: 'atelier/portail',
                number: 42,
                title: 'Affiner les droits',
                fact: 'Changes requested',
                head: 'a'.repeat(40),
                updatedAt: new Date(now - 120_000).toISOString(),
                forYou: true,
              },
            ],
          },
        ];
      },
      true,
      true,
      { now, today: true },
    );
    const original = rig.chat.handle.bind(rig.chat);
    rig.chat.handle = (req: Record<string, unknown>) =>
      'personal' in req ? personalPage(req.personal as { head: string; files?: number }, now) : original(req);

    const row = page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ });
    await expect(row).toBeVisible();
    await row.tap();
    const pullSheet = page.getByRole('region', { name: 'Détail GitHub' });
    await expect(pullSheet).toBeVisible();
    await expect(pullSheet.getByRole('heading', { level: 1, name: 'Affiner les droits' })).toBeVisible();

    // Drag halfway on the lone PR sheet and cancel: stays on the PR sheet.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 280 });
    expect(await page.locator('[data-layer=front]').evaluate((el) => el.id)).toBe('main-pane');
    expect(await page.locator('[data-layer=under]').evaluate((el) => el.id)).toBe('day-pane');
    await backEvent(page, { phase: 'cancel' });
    await expect(pullSheet).toBeVisible();

    // Commit gesture returns from the lone PR sheet straight to Aujourd’hui without leaving exit artifacts.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 280 });
    await commitBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
  });

  test('P1: a second swipe starting before the first popstate never reveals the left page and both back steps land in order', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const exporter = order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' });
    await day(page, {
      today: true,
      asks: [],
      subjects: [{ ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' }],
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
      },
    });

    // Two steps deep: Aujourd'hui -> Machine -> Order.
    await (await menu(page)).getByRole('menuitem', { name: /^atelier/ }).tap();
    await expect(page.getByRole('heading', { level: 1, name: 'atelier' })).toBeVisible();
    await page.locator('[data-part=machine] [data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    // First swipe commits, but its popstate has not arrived yet.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 280 });
    await backEvent(page, { phase: 'commit' });

    // Second swipe starts while first commit is still waiting for popstate.
    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 280 });
    await backEvent(page, { phase: 'progress', progress: 0.4, edge: 1, y: 280 });

    const duringSecond = await page.evaluate(() => {
      const front = document.getElementById('order-pane')!;
      return {
        frontVisibility: getComputedStyle(front).visibility,
        frontLayer: front.getAttribute('data-layer'),
      };
    });
    expect(duringSecond.frontVisibility).toBe('hidden');
    expect(duringSecond.frontLayer).toBe('gone');

    // Second swipe commits too; deliver both popstates in order.
    await backEvent(page, { phase: 'commit' });
    await page.evaluate(async () => {
      const first = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
      history.back();
      await first;
    });
    await expect(page.getByRole('heading', { level: 1, name: 'atelier' })).toBeVisible();

    await page.evaluate(async () => {
      const second = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
      history.back();
      await second;
    });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-layer]')).toHaveCount(0);
  });

  test('P2: an agent opened over « Tous les sujets » on a narrow phone shows the mounted list behind the gesture', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await pocket(page);
    await day(page, { ...afternoon(), today: true });

    await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).tap();
    const listAside = page.locator('#side-pane > aside[data-list]');
    await expect(listAside).toBeVisible();
    await listAside.getByRole('button', { name: /Nora/ }).tap();
    await expect(name(page)).toHaveText('Nora');

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    const mid = await page.evaluate(() => {
      const under = document.querySelector<HTMLElement>('[data-layer=under]');
      const front = document.querySelector<HTMLElement>('[data-layer=front]');
      return {
        frontText: front?.querySelector('h2')?.textContent?.trim(),
        underIsList: under?.hasAttribute('data-list') ?? false,
        underDisplay: under ? getComputedStyle(under).display : null,
        underHeight: under ? Math.round(under.getBoundingClientRect().height) : 0,
        underText: under?.textContent ?? '',
        shade: document.querySelectorAll('[data-back-shade]').length,
      };
    });
    expect(mid.frontText).toBe('Nora');
    expect(mid.underIsList).toBe(true);
    expect(mid.underDisplay).toBe('flex');
    expect(mid.underHeight).toBeGreaterThan(200);
    expect(mid.underText).toContain('Tous les sujets');
    expect(mid.shade).toBe(1);

    await backEvent(page, { phase: 'cancel' });
    await expect(name(page)).toHaveText('Nora');
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 300 });
    await commitBack(page);
    await expect(listAside).toBeVisible();
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
  });

  test('P3: « Ce qu’il fait pour toi » opened from « Échange » shows full #main-pane behind the gesture', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await pocket(page);
    await day(page, {
      today: true,
      asks: [],
      subjects: [search],
      decided: { proposals: 0, items: [] },
      prepare(chat) {
        seedMessages(chat, 14);
      },
    });

    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    const targetTurn = page.locator('#main-pane [data-part=transcript] [data-part=message][data-turn-seq="7"]');
    await page.locator('#main-pane > main').evaluate(
      (el) =>
        new Promise<void>((done) => {
          const target = el.querySelector<HTMLElement>('[data-part=message][data-turn-seq="7"]')!;
          el.addEventListener('scroll', () => requestAnimationFrame(() => done()), { once: true });
          target.scrollIntoView({ block: 'center' });
        }),
    );
    await expect(targetTurn).toBeInViewport();

    await page.locator('#main-pane [data-part=open-chief-page]').tap();
    await expect(page.locator('[data-part=chief-page]')).toBeVisible();

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    const mid = await page.evaluate(() => {
      const front = document.querySelector<HTMLElement>('[data-layer=front]');
      const under = document.querySelector<HTMLElement>('[data-layer=under]');
      const tx = under?.querySelector<HTMLElement>('[data-part=transcript]');
      return {
        frontId: front?.id ?? null,
        underId: under?.id ?? null,
        underHeight: under ? Math.round(under.getBoundingClientRect().height) : 0,
        txDisplay: tx ? getComputedStyle(tx).display : null,
        txHeight: tx ? Math.round(tx.getBoundingClientRect().height) : 0,
        shade: document.querySelectorAll('[data-back-shade]').length,
      };
    });
    expect(mid.frontId).toBe('day-pane');
    expect(mid.underId).toBe('main-pane');
    expect(mid.underHeight).toBeGreaterThan(500);
    expect(mid.txDisplay).not.toBe('none');
    expect(mid.txHeight).toBeGreaterThan(200);
    expect(mid.shade).toBe(1);

    await backEvent(page, { phase: 'cancel' });
    await expect(page.locator('[data-part=chief-page]')).toBeVisible();
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
    expect(await page.locator('#main-pane [data-part=transcript]').evaluate((el) => getComputedStyle(el).display)).toBe('none');

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.55, edge: 1, y: 300 });
    await commitBack(page);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('#main-pane [data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(targetTurn).toBeInViewport();
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
  });

  test('predictive back from Tous les sujets opened over an agent reveals that agent behind, not the day', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, { ...afternoon(), today: true });

    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');

    await page.keyboard.press('ControlOrMeta+k');
    await page.getByRole('searchbox').fill('Tous les sujets');
    await page.keyboard.press('Enter');
    await expect(page.locator('#side-pane > aside[data-list] [data-part=head] h2')).toHaveText('Tous les sujets');

    await backEvent(page, { phase: 'start', progress: 0, edge: 1, y: 300 });
    await backEvent(page, { phase: 'progress', progress: 0.5, edge: 1, y: 300 });
    const mid = await page.evaluate(() => {
      const front = document.querySelector<HTMLElement>('[data-layer=front]');
      const under = document.querySelector<HTMLElement>('[data-layer=under]');
      return {
        frontList: front?.hasAttribute('data-list') ?? false,
        underTag: under?.tagName ?? null,
        underId: under?.id ?? null,
        underHeading: under?.querySelector('h2')?.textContent?.trim() ?? null,
      };
    });
    expect(mid.frontList).toBe(true);
    expect(mid.underTag).toBe('ASIDE');
    expect(mid.underId).not.toBe('day-pane');
    expect(mid.underHeading).toBe('Nora');

    await commitBack(page);
    await expect(name(page)).toHaveText('Nora');
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
  });
});
