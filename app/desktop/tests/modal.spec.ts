import { expect, test, type Page } from '@playwright/test';
import { order } from './factory';
import { here, journal, open, source, visit } from './rig';
import { look } from './sheet';

// Each entry opens one dialog of the application from the page.
const dialogs: [string, (page: Page) => Promise<void>][] = [
  ['Raccourcis', (page) => page.keyboard.press('?')],
  ['Rechercher', (page) => page.keyboard.press('Control+k')],
  [
    'Résultat de la PR',
    async (page) => {
      await page.keyboard.press('p');
      await page.getByText('Affiner les droits').click();
      await page.getByRole('button', { name: 'Voir le résultat' }).click();
    },
  ],
];

const touch = (page: Page, selector: string) =>
  page
    .locator(selector)
    .first()
    .evaluate((el) => el.dispatchEvent(new Event('touchmove', { bubbles: true })));

for (const [name, show] of dialogs)
  test(`T10 · ${name} shields the page behind it`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const calls = journal(rig.chat);
    const marks = () => calls.filter((q) => q.read?.mark).length;
    await show(page);
    const dialog = page.getByRole('dialog', { name });
    await expect(dialog).toBeVisible();
    const current = page.locator('nav [aria-current]');
    const here = (await current.textContent())!;

    const close = dialog.getByRole('button', { name: /Fermer|Plus tard/ });
    await close.focus();
    for (const key of ['1', '2', '3', 'p', 'j', 'k', 'PageDown', '/']) await page.keyboard.press(key);
    await dialog.click({ position: { x: 4, y: 4 } });
    const box = (await dialog.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, 120);
    await page.mouse.move(20, 400);
    await page.mouse.wheel(0, 120);
    await touch(page, '[role=dialog]');
    for (const key of ['Tab', 'Tab', 'Tab', 'Shift+Tab']) {
      await page.keyboard.press(key);
      await expect
        .poll(() =>
          page.evaluate(() => {
            const el = document.activeElement!;
            return el === document.body || !!el.closest('[role=dialog]');
          }),
        )
        .toBe(true);
    }
    await expect(dialog).toBeVisible();
    await expect(current).toHaveText(here);

    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(current).toHaveText(here);
    expect(marks()).toBe(0);
  });

test(
  'T10 · losing private access closes a dialog and gives focus back',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    await page.keyboard.press('p');
    const row = page.locator('summary', { hasText: 'Affiner les droits' });
    await row.click();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
    rig.options.refuse = true;
    await dialog.getByText('Recharger le résultat').click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Voir le résultat' })).toHaveCount(0);
    await expect(row).toBeFocused();
    await page.keyboard.press('1');
    await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Fleet');
  },
);

for (const [name, show] of dialogs.slice(0, 2)) {
  /** The window gets narrow under it: its opener goes from the bar to the head of the day, and still has the focus back. */
  test(`${name} has a single vertical scroller even when the controls wrap`, { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true, { today: true });
    const trigger = name === 'Raccourcis' ? source(page) : page.getByRole('button', { name: 'Chercher', exact: true });
    await trigger.focus();
    await show(page);
    const dialog = page.getByRole('dialog', { name });
    await expect(dialog).toBeVisible();
    const owners = () => dialog.evaluate((popup) =>
      [popup, ...popup.querySelectorAll('*')].filter(
        (el) => /auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1,
      ).map((el) => el === popup ? 'dialog' : 'body'),
    );
    for (const height of [720, 210, 720]) {
      await page.setViewportSize({ width: 360, height });
      await page.evaluate(() => { document.documentElement.style.fontSize = '32px'; });
      await expect.poll(owners).toEqual([height === 210 ? 'dialog' : 'body']);
      await expect(dialog.getByRole('button', { name: 'Fermer' })).toBeInViewport();
    }
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(trigger).toBeFocused();
  });
}

/** The picture of what closed stays until the test lets it go. */
const hold = (page: Page) =>
  page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...how) {
      const fade = animate.apply(this, how);
      if (this.matches('[data-part=left]')) fade.pause();
      return fade;
    };
  });
const left = (page: Page) => page.locator('[data-part=left]');
const letGo = (page: Page) => left(page).evaluateAll((all) => all.forEach((el) => el.getAnimations()[0].finish()));

for (const [name, trigger, what, zIndex, line] of [
  ['a dialog', (page: Page) => page.getByRole('button', { name: 'Chercher' }), (page: Page) => page.getByRole('dialog'), '40'],
  ['a question', (page: Page) => page.getByRole('button', { name: 'Autres actions' }), (page: Page) => page.getByRole('alertdialog'), '50', 'Abandonner…'],
  ['a menu', source, (page: Page) => page.getByRole('menu'), '30'],
] as const)
  test(`What closes is gone at once, and ${name} leaves a picture that only fades`, { tag: '@flow' }, async ({ page }) => {
    await hold(page);
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await open(page, undefined, true, true, {
      prepare: (chat) => void Object.assign(chat.factory, { enabled: true, acts: true, orders: [order('export', 'building', Date.now())] }),
    });
    /** A question is asked from a menu, which leaves its own picture first. */
    const press = async () => {
      await trigger(page).click();
      if (line) await page.getByRole('menuitem', { name: line }).click();
      await expect(what(page)).toBeVisible();
      await letGo(page);
    };
    await visit(page, 'Usine');
    await look(page, 'Ordre export');
    await press();
    await expect(left(page)).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(what(page)).toHaveCount(0);
    await expect(trigger(page)).toBeFocused();
    await expect(left(page)).toHaveCount(1);
    expect(
      await left(page).evaluate((el) => {
        const { duration, easing } = el.getAnimations()[0].effect!.getTiming();
        const { zIndex } = getComputedStyle(el);
        const moves = el.getAnimations({ subtree: true }).filter((one) => one.playState === 'running').length;
        return { duration, easing, zIndex, moves, named: el.querySelectorAll('[id], [role]').length };
      }),
    ).toEqual({ duration: 120, easing: 'cubic-bezier(0.4, 0, 1, 1)', zIndex, moves: 0, named: 0 });
    // The page behind it answers.
    await visit(page, 'Mes PR');
    await expect(here(page)).toHaveText(/^Mes PR/);
    // The view can change before its menu unmounts. Release both paused
    // fades together, once the menu has left its own picture.
    await expect(left(page)).toHaveCount(2);
    await letGo(page);
    await expect(left(page)).toHaveCount(0);
    // With less motion asked, nothing is left.
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await visit(page, 'Usine');
    await look(page, 'Ordre export');
    await press();
    await page.keyboard.press('Escape');
    await expect(what(page)).toHaveCount(0);
    await expect(trigger(page)).toBeFocused();
    await expect(left(page)).toHaveCount(0);
  });

test('The picture of a menu keeps the lines that it had, whatever its choice changes', { tag: '@flow' }, async ({ page }) => {
  await hold(page);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page, undefined, true, true);
  await source(page).click();
  const menu = page.getByRole('menu');
  await expect(menu).toBeVisible();
  const lines = await menu.innerText();
  // The lines of both machines change with the one that is read.
  await menu.getByRole('menuitem', { name: 'macbook-work' }).click();
  await expect(left(page)).toHaveCount(1);
  expect(await left(page).innerText()).toBe(lines);
});

test('The list of profiles leaves a picture too, and the keyboard goes to the message once one is chosen', { tag: '@flow' }, async ({ page }) => {
  await hold(page);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page, undefined, true, true);
  const button = page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
  const list = page.getByRole('listbox', { name: 'Profils Fleet' });
  for (const [close, next] of [
    [() => page.keyboard.press('Escape'), button],
    [() => list.getByRole('option').first().click(), page.getByRole('textbox', { name: 'Message à Fleet' })],
  ] as const) {
    await button.click();
    await expect(list).toBeVisible();
    const lines = await list.innerText();
    await close();
    await expect(list).toHaveCount(0);
    await expect(next).toBeFocused();
    await expect(left(page)).toHaveCount(1);
    expect(await left(page).innerText()).toBe(lines);
    await letGo(page);
    await expect(left(page)).toHaveCount(0);
  }
  // A profile that is gone has a line of its own, until its choice takes it away.
  await page.evaluate(() => localStorage.setItem('fleet:dialogue:local:profile', JSON.stringify({ version: 2, id: 'gone', fingerprint: 'v1:' + '0'.repeat(64) })));
  await page.reload();
  await expect(button).toContainText('gone');
  await button.click();
  await expect(list).toBeVisible();
  const lines = await list.innerText();
  await list.getByRole('option', { name: 'Revenir au profil par défaut' }).click();
  await expect(button).toContainText('Claude');
  await expect(left(page)).toHaveCount(1);
  expect(await left(page).innerText()).toBe(lines);
});

test('What closes while it opens fades from where it had come', { tag: '@flow' }, async ({ page }) => {
  await hold(page);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page, undefined, true, true);
  const dialog = page.getByRole('dialog', { name: 'Rechercher' });
  /** The page thinks that this long went by since it was asked first. */
  const later = (time: number) =>
    page.evaluate((time) => {
      const now = performance.timeOrigin;
      performance.now = () => now + time;
    }, time);
  for (const [open, state] of [
    [0, { opacity: '0', translate: '0px 8px' }],
    [180, { opacity: '1', translate: 'none' }],
  ] as const) {
    await later(0);
    await page.keyboard.press('Control+k');
    await expect(dialog).toBeVisible();
    await later(open);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    expect(
      await left(page).locator('.layer').evaluate((el) => {
        const { opacity, translate } = getComputedStyle(el);
        return { opacity, translate };
      }),
    ).toEqual(state);
    await letGo(page);
    await expect(left(page)).toHaveCount(0);
  }
});

test('A dialog fades from where it was read', { tag: '@flow' }, async ({ page }) => {
  await hold(page);
  await page.setViewportSize({ width: 1280, height: 420 });
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page, undefined, true, true);
  await page.keyboard.press('?');
  const dialog = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(dialog).toBeVisible();
  const scroller = '.overflow-y-auto';
  await dialog.locator(scroller).evaluate(
    (el) =>
      new Promise((moved) => {
        el.addEventListener('scroll', moved, { once: true });
        el.scrollTop = 90;
      }),
  );
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  expect(await left(page).locator(scroller).evaluate((el) => el.scrollTop)).toBe(90);
});

test('A dialog that takes the place of another one finds its veil there', { tag: '@flow' }, async ({ page }) => {
  await hold(page);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(
    page,
    (b) => {
      b.needsYou.blocked.more = 3;
      b.needsYou.unknown.more = 2;
    },
    true,
    true,
    {
      prepare: (chat) => {
        chat.queue.enabled = true;
        chat.blockages.enabled = true;
      },
    },
  );
  const veil = page.locator('.veil:not([data-part=left] *)');
  const pictured = left(page).locator('.veil');
  await page.getByRole('button', { name: 'Toutes les demandes' }).click();
  await expect(veil).toHaveCSS('animation-name', 'appear');
  await page.getByRole('dialog').getByRole('button', { name: 'Voir les agents bloqués' }).click();
  await expect(page.getByRole('dialog', { name: 'Agents bloqués' })).toBeVisible();
  await expect(veil).toHaveCSS('animation-name', 'none');
  await expect(left(page)).toHaveCount(1);
  await expect(pictured).toHaveCount(0);
  await letGo(page);
  await expect(left(page)).toHaveCount(0);
  // The last one takes it away.
  await page.keyboard.press('Escape');
  await expect(pictured).toHaveCount(1);
});
