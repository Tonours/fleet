import { expect, test, type Locator, type Page } from '@playwright/test';
import { order } from './factory';
import { personal } from './personal';
import { small } from './phone';
import { entries } from './queue';
import { find, headline, open, plus, projectPage, seedMessages, today, toProject, tour, visit } from './rig';
import { look, other, sheet, steps } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`';
const shades = {
  light: { press: 'rgba(20, 20, 30, 0.07)', main: 'rgba(255, 255, 255, 0.2)' },
  dark: { press: 'rgba(255, 255, 255, 0.08)', main: 'rgba(0, 0, 0, 0.16)' },
};
const over = (shade: string) => `linear-gradient(${shade}, ${shade})`;
/** What lies over the ground of a control. */
const shade = (part: Locator) => part.evaluate((el) => getComputedStyle(el).backgroundImage);
const ground = (part: Locator) => part.evaluate((el) => getComputedStyle(el).backgroundColor);
/** What fades now, by the property that it changes. */
const fades = (page: Page) =>
  page.evaluate(() => [...new Set(document.getAnimations().flatMap((one) => (one instanceof CSSTransition ? [one.transitionProperty] : [])))].sort());
/** What the hand has left on the page. */
const marked = (page: Page) => page.locator('[data-press], [data-still], [data-back]');
const middle = async (part: Locator) => {
  const { x, y, width, height } = (await part.boundingBox())!;
  return { x: x + width / 2, y: y + height / 2 };
};

const factory = (page: Page) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        projects: ['web'],
        orders: [
          order('export', 'reviewing', now, { title: 'Exporter', who: 'owner', hold: why, action: why }),
          order('menu', 'building', now, { title: 'Garder le menu' }),
        ],
      });
    },
  });
/** The pointer rests in a corner where nothing answers it. */
const away = (page: Page) => page.mouse.move(2, page.viewportSize()!.height - 2);
const queue = (page: Page) =>
  open(page, undefined, true, true, {
    now,
    prepare: ({ queue }) => void Object.assign(queue, { enabled: true, items: entries('proposal', 12, now, 'p') }),
  });

for (const colorScheme of ['light', 'dark'] as const) {
  const { press, main } = shades[colorScheme];
  test(`What is pressed shows it in the same frame, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme, reducedMotion: 'no-preference' });
    const pressed = async (part: Locator, shown = press, box = part) => {
      await part.hover();
      expect(await shade(box)).not.toBe(over(shown));
      await page.mouse.down();
      expect(await shade(box)).toBe(over(shown));
      // It lets go once the pointer has slid off, and nothing is done.
      await away(page);
      await expect(box).not.toHaveAttribute('data-press');
      await page.mouse.up();
    };
    await factory(page);
    await pressed(page.getByRole('button', { name: 'Chercher' }));
    await pressed(today(page));
    await pressed(page.getByRole('button', { name: 'Nouveau travail' }));
    await toProject(page);
    // The name of an order has its whole line as a target, and the line says it.
    await pressed(projectPage(page).locator('[data-work=menu] [data-item]'), press, projectPage(page).locator('[data-work=menu] [data-item]'));
    await look(page, 'Exporter');
    await pressed(sheet(page).getByRole('button', { name: 'Relancer' }), main);
    await pressed(sheet(page).getByRole('button', { name: 'Autres actions' }));
    await pressed(steps(page).nth(1));
    await page.keyboard.press('Control+k');
    await pressed(page.getByRole('dialog').getByRole('option').nth(1));
    await expect(marked(page)).toHaveCount(0);
  });
}

/** What a press leaves as it is. */
const mute = (page: Page) =>
  page.evaluate(() => {
    const look = (el: Element) => {
      const { backgroundImage, textDecorationLine, textDecorationColor } = getComputedStyle(el);
      return [backgroundImage.includes('rgba(0, 0, 0, 0)') ? 'none' : backgroundImage, textDecorationLine === 'none' || textDecorationColor].join();
    };
    const hand = (el: Element, type: string) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'mouse' }));
    return [...document.querySelectorAll<HTMLElement>('button, a, summary, select, .choice-row:not(:has(textarea)), [role=option], [role^=menuitem]')]
      .filter((el) => el.checkVisibility({ visibilityProperty: true }) && !el.matches(':disabled, [aria-disabled=true]'))
      .filter((el) => {
        hand(el, 'pointerdown');
        const shows = document.querySelector('[data-press]');
        const pressed = shows && look(shows);
        hand(el, 'pointercancel');
        return !shows || look(shows) === pressed;
      })
      .map((el) => el.outerHTML.slice(0, 160));
  });

/** The controls that the pointer can shade, one of each kind on each ground, and the ground of the one at a place. */
const shaded = 'button:not(.inline, [data-variant=link], [aria-current]), summary, .choice-row:not(:has(:checked, textarea))';
const places = (page: Page) =>
  page.evaluate((shaded) => {
    const behind = (el: Element | null): string => (el ? getComputedStyle(el).backgroundColor.replace(/^rgba\(0, 0, 0, 0\)$/, '') || behind(el.parentElement) : '');
    return [...document.querySelectorAll<HTMLElement>(shaded)]
      .filter((el) => el.checkVisibility({ visibilityProperty: true }) && !el.matches(':disabled, [aria-disabled=true]'))
      .flatMap((el) => {
        const { left, top, width, height } = el.getBoundingClientRect();
        const [x, y] = [left + width / 2, top + height / 2];
        const kind = [el.dataset.variant ?? el.role ?? el.tagName, behind(el), behind(el.parentElement), getComputedStyle(el).getPropertyValue('--accent')].join();
        return document.elementFromPoint(x, y)?.closest(shaded) === el ? [{ x, y, kind, name: el.outerHTML.slice(0, 160) }] : [];
      });
  }, shaded);
const painted = (page: Page, x: number, y: number) =>
  page.evaluate(
    ([x, y]) => {
      const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
      const grounds = document.elementsFromPoint(x, y).map((el) => getComputedStyle(el).backgroundColor);
      for (const color of grounds.reverse()) {
        canvas.fillStyle = color;
        canvas.fillRect(0, 0, 1, 1);
      }
      return canvas.getImageData(0, 0, 1, 1).data[0];
    },
    [x, y],
  );
/** Those that look the same under the pointer: less than eight levels out of 255. */
async function flat(page: Page, seen: Set<string>) {
  const same: string[] = [];
  for (const { x, y, kind, name } of await places(page)) {
    if (seen.has(kind)) continue;
    seen.add(kind);
    await away(page);
    const rest = await painted(page, x, y);
    await page.mouse.move(x, y);
    if (Math.abs((await painted(page, x, y)) - rest) < 8) same.push(name);
  }
  await away(page);
  return same;
}

for (const colorScheme of ['light', 'dark'] as const)
  test(`No press and no hover is mute, on any surface, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    test.slow();
    await page.emulateMedia({ colorScheme });
    const seen = new Set<string>();
    await tour(page, async (name) => {
      expect.soft(await mute(page), name).toEqual([]);
      expect.soft(await flat(page, seen), `${name}, under the pointer`).toEqual([]);
      if (name !== 'Review · livrée') return;
      // A question has a foot of its own.
      await page.getByText('Retirer le suivi').click();
      await expect(page.getByRole('alertdialog')).toBeVisible();
      expect.soft(await flat(page, seen), 'a question, under the pointer').toEqual([]);
      await page.keyboard.press('Escape');
      await expect(page.getByRole('alertdialog')).toHaveCount(0);
    });
    expect(seen.size).toBeGreaterThan(8);
  });

test('An answer is pressed like the rest, and what is off not at all', { tag: '@flow' }, async ({ page }) => {
  await open(page, personal, true, true);
  const answer = page.locator('.choice-row').first();
  const next = page.getByRole('button', { name: 'Continuer' });
  await expect(next).toBeDisabled();
  const off = await ground(next);
  await next.hover({ force: true });
  await page.mouse.down();
  expect(await shade(next)).toBe('none');
  expect(await ground(next)).toBe(off);
  await page.mouse.up();
  await answer.hover();
  await page.mouse.down();
  expect(await shade(answer)).toBe(over(shades.light.press));
  await page.mouse.up();
  await expect(answer.getByRole('radio')).toBeChecked();
  await expect(next).toBeEnabled();
  // The space bar holds what it is about to press.
  await next.focus();
  await page.keyboard.down('Space');
  await page.mouse.move(300, 300);
  await page.mouse.move(310, 300);
  expect(await shade(next)).toBe(over(shades.light.main));
  await page.keyboard.up('Space');
  await expect(page.locator('[data-press]')).toHaveCount(0);
  // The line of a menu that is off hears the pointer.
  const line = (await plus(page)).getByRole('menuitem', { disabled: true });
  await line.hover({ force: true });
  await page.mouse.down();
  expect(await shade(line)).toBe('none');
  await page.mouse.up();
});

test('What is off says nothing under the pointer, whatever its kind', { tag: '@flow' }, async ({ page }) => {
  await factory(page);
  const kinds = new Set<string | null>();
  const read = async () => {
    await look(page, 'Exporter');
    await expect(sheet(page).getByRole('button', { name: 'Relancer' })).toBeVisible();
    /** It comes later and stands before that act, which would leave the places that are counted below. */
    await expect(sheet(page).getByRole('button', { name: 'Échange' })).toBeVisible();
  };
  for (const opens of [() => toProject(page), read]) {
    await opens();
    for (const one of await page.locator('[data-variant]:visible').all()) {
      kinds.add(await one.getAttribute('data-variant'));
      const was = await one.getAttribute('aria-disabled');
      await one.evaluate((el) => el.setAttribute('aria-disabled', 'true'));
      const shades = () => one.evaluate((el) => [getComputedStyle(el).backgroundColor, getComputedStyle(el).color]);
      await away(page);
      const rest = await shades();
      await one.hover({ force: true });
      expect(await shades(), await one.innerText()).toEqual(rest);
      await one.evaluate((el, had) => (had === null ? el.removeAttribute('aria-disabled') : el.setAttribute('aria-disabled', had)), was);
    }
  }
  expect([...kinds]).toEqual(expect.arrayContaining(['default', 'ghost', 'outline']));
});

test('No rule looks down for a mark of the hand: each press would work out the styles of the whole page', { tag: '@component' }, async ({ page }) => {
  await open(page);
  const found = await page.evaluate(() => {
    const looked = (selector: string) =>
      [...selector.matchAll(/:has\(/g)].map(({ index }) => {
        let [depth, end] = [1, index + 5];
        for (; depth && end < selector.length; end++) depth += selector[end] === '(' ? 1 : selector[end] === ')' ? -1 : 0;
        return selector.slice(index, end);
      });
    const inside = (all: CSSRuleList): string[] =>
      [...all].flatMap((rule) => [
        ...(rule instanceof CSSStyleRule ? looked(rule.selectorText) : []),
        ...(rule instanceof CSSStyleRule || rule instanceof CSSGroupingRule ? inside(rule.cssRules) : []),
      ]);
    return [...document.styleSheets].flatMap(({ cssRules }) => inside(cssRules));
  });
  expect(found.length).toBeGreaterThan(20);
  expect(found.filter((one) => /data-(press|still|back|held)/.test(one))).toEqual([]);
});

test('The figures of the answers stay while one is pressed', { tag: '@flow' }, async ({ page }) => {
  await open(page, personal, true, true);
  const figures = page.locator('[data-part=choice-key]:visible');
  await headline(page).focus();
  await expect(figures.nth(1)).toBeVisible();
  const all = await figures.count();
  await page.locator('.choice-row').first().hover();
  await page.mouse.down();
  await expect(page.locator('.choice-row').first()).toHaveAttribute('data-press');
  await expect(figures).toHaveCount(all);
  await page.mouse.up();
  await expect(figures).toHaveCount(all);
});

test('The line of a list is pressed from one edge to the other', { tag: '@flow' }, async ({ page }) => {
  await queue(page);
  await find(page, 'Toutes les demandes');
  const row = page.getByRole('dialog').locator('[data-reference]').first();
  await row.hover();
  const sides = () => row.evaluate((el) => getComputedStyle(el).boxShadow);
  const before = await sides();
  await page.mouse.down();
  expect(await shade(row)).toBe(over(shades.light.press));
  expect(await sides()).not.toBe(before);
  expect((await sides()).split('rgba(20, 20, 30, 0.07)')).toHaveLength(3);
  await away(page);
  await page.mouse.up();
  await expect(marked(page)).toHaveCount(0);
  // The wheel takes it away from under the hand.
  await row.hover();
  await page.mouse.down();
  await expect(row).toHaveAttribute('data-press');
  await page.mouse.wheel(0, 300);
  await expect(page.locator('[data-press]')).toHaveCount(0);
  await page.mouse.up();
});

test('Where the system sets the colours, a press has a line', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.emulateMedia({ forcedColors: 'active' });
  const { holdRequest } = await factory(page);
  const search = page.getByRole('button', { name: 'Chercher' });
  await search.hover();
  await expect(search).toHaveCSS('outline-style', 'none');
  await page.mouse.down();
  await expect(search).toHaveCSS('outline-style', 'solid');
  await away(page);
  await page.mouse.up();
  await expect(search).toHaveCSS('outline-style', 'none');
  // It keeps the line until its mark comes.
  await look(page, 'Exporter');
  holdRequest('order');
  await (await other(page, 'Abandonner…')).click();
  const ask = page.getByRole('alertdialog');
  await ask.getByLabel('Pourquoi').fill('Plus utile');
  await page.clock.pauseAt(now + 60_000);
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await expect(ask.locator('[data-waiting=""]')).toHaveCSS('outline-style', 'solid');
  await page.clock.runFor(300);
  await expect(ask.locator('[data-waiting=late]')).toHaveCSS('outline-style', 'none');
});

test('The pointer shades at once, what it leaves goes back in 100 ms, and what changes its kind takes no time', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page, personal, true, true);
  const [first, second] = [page.locator('.choice-row').first(), page.locator('.choice-row').nth(1)];
  const rest = await ground(first);
  await first.hover();
  expect(await fades(page)).toEqual([]);
  const shaded = await ground(first);
  expect(shaded).not.toBe(rest);
  // Read before the page has drawn a frame: it starts from the shade (color-mix transitions may serialize in oklab).
  const rgb = (color: string) =>
    first.evaluate((_, c) => {
      const ctx = document.createElement('canvas').getContext('2d')!;
      ctx.fillStyle = c;
      ctx.fillRect(0, 0, 1, 1);
      return [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3).join(',');
    }, color);
  await first.evaluate((el) =>
    addEventListener(
      'pointerout',
      () =>
        queueMicrotask(() => {
          const { backgroundColor, transitionDuration } = getComputedStyle(el);
          const ctx = document.createElement('canvas').getContext('2d')!;
          ctx.fillStyle = backgroundColor;
          ctx.fillRect(0, 0, 1, 1);
          const channels = [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3).join(',');
          document.body.dataset.left = `${channels} ${transitionDuration}${el.matches(':hover') ? ' under' : ''}`;
        }),
      { once: true },
    ),
  );
  await away(page);
  await expect(page.locator('body')).toHaveAttribute('data-left', `${await rgb(shaded)} 0.1s`);
  await expect(marked(page)).toHaveCount(0);
  expect(await ground(first)).toBe(rest);

  await page.keyboard.press('1');
  expect(await fades(page)).toEqual([]);
  await expect(first.getByRole('radio')).toBeChecked();
  const chosen = await ground(first);
  await page.keyboard.press('2');
  expect(await fades(page)).toEqual([]);
  await expect(second.getByRole('radio')).toBeChecked();
  // Neither does it under the mouse: only the shade of the press goes back, and the pointer hides nothing of the choice.
  await first.hover();
  await page.evaluate(() => {
    const ran: string[] = [];
    Object.assign(window, { ran });
    addEventListener('transitionrun', ({ propertyName }) => ran.push(propertyName));
  });
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => page.evaluate(() => Reflect.get(window, 'ran'))).toEqual(['--shade']);
  await expect(first.getByRole('radio')).toBeChecked();
  expect(await ground(first)).toBe(chosen);
});

test('What comes under a pointer that stays still takes no shade until it moves', { tag: '@flow' }, async ({ page }) => {
  await factory(page);
  await toProject(page);
  const row = projectPage(page).getByRole('button', { name: /Garder le menu/ });
  await expect(row).toBeVisible();
  const at = await middle(row);
  await look(page, 'Exporter');
  await page.mouse.move(at.x, at.y);
  await expect(sheet(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(row).toBeVisible();
  const rest = await ground(row);
  await expect.poll(() => row.evaluate((el) => el.matches(':hover'))).toBe(true);
  expect(await ground(row)).toBe(rest);
  await page.mouse.move(at.x + 2, at.y);
  expect(await ground(row)).not.toBe(rest);
});

test.describe('under a finger', () => {
  test.use(small);
  const finger = async (page: Page) => {
    const session = await page.context().newCDPSession(page);
    return (type: 'touchStart' | 'touchMove' | 'touchEnd', at?: { x: number; y: number }) =>
      session.send('Input.dispatchTouchEvent', { type, touchPoints: at ? [at] : [] });
  };
  test('A line waits a moment before it is pressed, a button and a link do not, and a scroll lets go of all', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await queue(page);
    const touch = await finger(page);
    // A link has no ground to shade: its line takes the ink of its words.
    const link = page.getByRole('button', { name: 'Interface', exact: true });
    const inked = () => link.evaluate((el) => getComputedStyle(el).textDecorationColor === getComputedStyle(el).color);
    const on = await middle(link);
    expect(await inked()).toBe(false);
    await touch('touchStart', on);
    expect(await inked()).toBe(true);
    expect(await shade(link)).toBe(over('rgba(0, 0, 0, 0)'));
    await touch('touchMove', { x: on.x, y: on.y + 60 });
    await expect(link).not.toHaveAttribute('data-press');
    await touch('touchEnd');
    await visit(page, 'Aujourd’hui');
    const search = page.getByRole('button', { name: 'Chercher' });
    await touch('touchStart', await middle(search));
    expect(await shade(search)).toBe(over(shades.light.press));
    await touch('touchEnd');
    await page.keyboard.press('Escape');
    await find(page, 'Toutes les demandes');
    await page.clock.pauseAt(now + 60_000);
    const row = page.getByRole('dialog').locator('[data-reference]').nth(3);
    const at = await middle(row);
    await touch('touchStart', at);
    await page.clock.runFor(69);
    expect(await shade(row)).toBe('none');
    await page.clock.runFor(1);
    expect(await shade(row)).toBe(over(shades.light.press));
    for (const by of [10, 30, 60]) await touch('touchMove', { x: at.x, y: at.y - by });
    await expect(row).not.toHaveAttribute('data-press');
    await touch('touchEnd');
    await expect(row).toBeVisible();
  });

  test('What unfolds waits like a line', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const step = { id: 'one', kind: 'tool', title: 'git status', detail: 'git status --short', status: 'running' };
    await open(page, (board) => { board.needsYou.questions.items = []; }, true, true, {
      now,
      prepare(chat) {
        seedMessages(chat, 1);
        Object.assign(chat.turns[0], { state: 'pending', reply: null, finished: null, live: { steps: [step], text: '' } });
      },
    });
    const touch = await finger(page);
    await page.locator('[data-part=open-exchange]').tap();
    const fold = page.locator('[data-part=turn-steps] summary');
    await fold.scrollIntoViewIfNeeded();
    await expect(fold).toBeInViewport({ ratio: 1 });
    await page.clock.pauseAt(now + 60_000);
    await touch('touchStart', await middle(fold));
    await page.clock.runFor(69);
    expect(await shade(fold)).toBe('none');
    await page.clock.runFor(1);
    expect(await shade(fold)).toBe(over(shades.light.press));
    await touch('touchEnd');
  });
});

/** The pointer stands where the press is: a browser tells of it again once the page has moved, and a press elsewhere would end there. */
const press = async (page: Page, part: Locator) => {
  const { x, y } = await middle(part);
  const [clientX, clientY] = [Math.round(x), Math.round(y)];
  await page.mouse.move(clientX, clientY);
  await part.dispatchEvent('pointerdown', { bubbles: true, pointerType: 'touch', clientX, clientY });
};

test('A list of choices looks pressed under the hand, and lets go when its menu takes the release', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    now,
    prepare({ factory, queue: q }) {
      Object.assign(factory, { enabled: true, acts: true, projects: ['portail', 'api'], orders: [] });
      q.enabled = true;
      q.items = entries('proposal', 2, now, 'p');
      q.proposals = {
        p0: {
          ...{ id: 'p0', agent: 'ops', project: 'portail', tool: 'github.comment', args: { number: 42 }, summary: 'Répondre' },
          ...{ preconditions: [], status: 'pending', createdAt: new Date(now - 60_000).toISOString() },
          expiresAt: new Date(now + 3_600_000).toISOString(),
        },
      };
    },
  });
  await page.getByRole('button', { name: 'Nouveau travail' }).click();
  const pick = page.getByRole('combobox', { name: 'Projet' });
  await expect(pick).toBeEnabled();
  const word = pick.locator('..');
  await press(page, pick);
  await expect(word).toHaveAttribute('data-press', '');
  await expect.poll(() => shade(word)).toBe(over(shades.light.press));
  await pick.dispatchEvent('change', { bubbles: true });
  await expect(page.locator('[data-press]')).toHaveCount(0);

  await find(page, 'Toutes les demandes');
  const list = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await list.locator('[data-reference]').first().click();
  await list.getByRole('radio', { name: /Refuser/ }).check();
  const reason = list.getByRole('combobox', { name: 'Raison' });
  await expect(reason).toBeEnabled();
  await press(page, reason);
  await expect(reason).toHaveAttribute('data-press', '');
  await expect.poll(() => shade(reason)).toBe(over(shades.light.press));
  await reason.dispatchEvent('blur');
  await expect(page.locator('[data-press]')).toHaveCount(0);
});
