import { expect, test, type Page } from '@playwright/test';
import {
  afterWorkspaceResize,
  attention,
  faint,
  filled,
  focusMark,
  headline,
  open,
  openCheck,
  recall,
  request,
  seedMessages,
  source,
  stopped,
  tinted,
  today,
  tool,
} from './rig';
import { personal } from './personal';
import type { Reading } from '../src/desktop';

test.use({ timezoneId: 'Europe/Paris' });

/** How fresh the source is, on its button. */
const fresh = (page: Page, state: string) =>
  expect(source(page)).toHaveAccessibleName('Source Fleet : Ce poste, ' + state);
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });

function makeMixed(b: Reading) {
  personal(b);
  b.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  b.needsYou.blocked = { items: [{ name: 'worker-paiement' }], more: 0 };
  b.needsYou.trust = { items: [{ project: 'api' }, { project: 'api' }], more: 1 };
  b.desktop.agents = ['Iris', 'Oscar', 'Atlas'].map((name, i) => ({
    name,
    project: ['Portail', 'Docs', 'Paiement'][i],
    state: 'running',
    fact: ['Analyse CI', 'Prépare le changelog', 'Relit les permissions'][i],
  }));
}

function makeQuiet(b: Reading) {
  makeMixed(b);
  b.needsYou.questions = { items: [], more: 0 };
  b.needsYou.proposals = { items: [], more: 0 };
  b.needsYou.unknown = { items: [], more: 0 };
  b.needsYou.blocked = { items: [], more: 0 };
  b.needsYou.trust = { items: [], more: 0 };
}

function seedNineTurns(chat: Awaited<ReturnType<typeof open>>['chat']) {
  seedMessages(chat, 9);
  Object.assign(chat.turns.at(-1)!, {
    message: 'Que reste-t-il à vérifier ?',
    reply:
      '**Portail**\n\nLa compilation est terminée. Un commentaire attend une réponse sur atelier/portail#42.\n\n- [x] Vérifier les droits sur les contacts\n- [ ] Confirmer le comportement des dossiers\n\n**Documentation**\n\nLe ticket PRD-19 reprend les changements de navigation.\n\nhttps://linear.app/atelier/issue/PRD-19/navigation-du-portail\n\nhttps://github.com/atelier/portail/pull/42',
  });
}

test(
  'G2 · a queue that arrives over nine turns read 155px above their end moves nothing, and its first request is in view',
  { tag: '@flow' },
  async ({ page }) => {
    const now = Date.parse('2026-12-15T10:00:00Z');
    await page.clock.install({ time: now });
    await page.setViewportSize({ width: 1280, height: 1000 });
    let arrived = false;
    let tick = 0;
    const rig = await open(
      page,
      (b) => {
        b.at = new Date(now + 1000 * ++tick).toISOString();
        if (arrived) makeMixed(b);
        else makeQuiet(b);
      },
      true,
      true,
      { eligible: false, now },
    );

    seedNineTurns(rig.chat);
    const seededDispatches = rig.chat.state.dispatches;
    await rig.refresh();

    const main = page.getByRole('main');
    const anchor = page.getByText('Documentation', { exact: true });
    await expect(anchor).toBeVisible();
    await expect(headline(page)).toContainText('Rien ne t’attend.');
    await expect(request(page)).toHaveCount(0);

    // Draft in the composer, then scroll up 155 px from the bottom while keeping composer focused (as with trackpad/wheel).
    const input = composer(page);
    const draft = 'Je termine la relecture de la section Documentation.';
    await input.fill(draft);
    await expect(input).toBeFocused();
    await main.evaluate((el) => {
      el.scrollTop -= 155;
    });
    expect(await main.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeGreaterThanOrEqual(140);
    await expect(input).toBeFocused();

    // Observe status announcements during incoming queue refresh. Only what starts to wait is said, once.
    const watched = await page.evaluate(() => {
      const host = window as Window & { __statusMutations?: number };
      host.__statusMutations = 0;
      const obs = new MutationObserver(() => {
        host.__statusMutations = (host.__statusMutations ?? 0) + 1;
      });
      const regions = document.querySelectorAll('[data-part=late], #notices, [data-part=stopped] [role=status]');
      for (const status of regions) obs.observe(status, { childList: true, characterData: true, subtree: true });
      return regions.length;
    });
    expect(watched).toBe(3);

    const yBefore = (await anchor.boundingBox())!.y;

    // 8 decisions + uncertain outcome + blocked + trust + omitted arrive on an automatic poll while typing.
    arrived = true;
    await page.clock.fastForward(5100);
    await expect(page.locator('[data-part=ask-decision] h2')).toHaveText(/on grise le bouton/);
    await page.waitForTimeout(100);

    // Anchor must not drift, focus must stay in composer (not stolen), draft must be untouched.
    const yAfterArrival = (await anchor.boundingBox())!.y;
    expect(Math.abs(yAfterArrival - yBefore)).toBeLessThanOrEqual(1);
    await expect(input).toBeFocused();
    await page.keyboard.type(' Suite 1.');
    await expect(input).toHaveValue(draft + ' Suite 1.');
    await expect(page.getByRole('radio', { checked: true })).toHaveCount(0);

    // A second unchanged poll must still not announce anything on role="status".
    await page.clock.fastForward(5100);
    const mutations = await page.evaluate(
      () => (window as Window & { __statusMutations?: number }).__statusMutations ?? 0,
    );
    expect(mutations).toBe(0);

    // Preserve typography (16px messages, 24px question) and bottom follow button.
    const msgSize = await page
      .locator('[data-part=message] .reading-copy p')
      .last()
      .evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(msgSize).toBe(16);
    await expect(page.getByRole('button', { name: 'Dernier message' })).toBeVisible();

    // What waits is counted on the day, from every space.
    await expect(today(page)).toHaveAccessibleName('Aujourd’hui 17 pour toi');

    await expect(headline(page)).toHaveText(/Huit décisions et quatre vérifications t’attendent\.$/);
    await expect(page.locator('[data-part=opening]')).toContainText('Une demande n’est pas dans ce relevé.');
    await expect(request(page)).toBeInViewport({ ratio: 1 });
    const questionSize = await request(page)
      .locator('h2')
      .evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(questionSize).toBe(24);
    await expect(recall(page)).toHaveCount(0);

    // Returning to bottom follow still works cleanly.
    await page.getByRole('button', { name: 'Dernier message' }).click();
    const gap = await main.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);
    expect(gap).toBeLessThanOrEqual(2);
    expect(rig.chat.state.dispatches).toBe(seededDispatches);
    expect(rig.chat.decisions.calls).toHaveLength(0);
  },
);

test(
  'G2 · checks alone are counted on one line, and asked once chosen, and the day counts them in ink',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    let arrived = false;
    const rig = await open(
      page,
      (b) => {
        makeQuiet(b);
        if (arrived) {
          b.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
          b.needsYou.trust = { items: [{ project: 'api' }], more: 2 };
        }
      },
      true,
      true,
      { eligible: false },
    );

    seedNineTurns(rig.chat);
    const seededDispatches = rig.chat.state.dispatches;
    await rig.refresh();

    const main = page.getByRole('main');
    const anchor = page.getByText('Documentation', { exact: true });
    await expect(main.locator('[data-part=message]')).toHaveCount(9);
    await afterWorkspaceResize(page);
    await main.evaluate((el) => {
      el.scrollTop -= 155;
    });
    const yBefore = (await anchor.boundingBox())!.y;

    arrived = true;
    await rig.refresh();
    await page.waitForTimeout(150);

    expect(Math.abs((await anchor.boundingBox())!.y - yBefore)).toBeLessThanOrEqual(1);

    await expect(headline(page)).toContainText('Deux vérifications t’attendent.');
    await expect(page.locator('[data-part=opening]')).toContainText('Deux demandes ne sont pas dans ce relevé.');
    await expect(request(page)).toHaveCount(0);
    await expect(today(page)).toHaveAccessibleName('Aujourd’hui 7 pour toi');
    expect(await attention(page), 'the bar').toEqual([]);
    await openCheck(page, 'Slack');
    await expect(request(page)).toBeInViewport({ ratio: 1 });
    await expect(request(page).getByRole('heading')).toHaveText('Envoi Slack incertain');
    await expect(headline(page)).toBeFocused();
    expect(Math.abs((await anchor.boundingBox())!.y - yBefore)).toBeLessThanOrEqual(1);
    await expect(request(page).getByRole('button', { name: 'M’en parler' })).toBeVisible();
    expect(await attention(page)).toEqual(['pastille']);
    expect(await tinted(page)).toEqual([]);

    await request(page).getByRole('button', { name: 'api', exact: true }).click();
    await expect(request(page).getByRole('heading')).toHaveText('Claude Code ne fait pas encore confiance à ce dépôt.');
    await expect(headline(page)).toBeFocused();
    expect(Math.abs((await anchor.boundingBox())!.y - yBefore)).toBeLessThanOrEqual(1);

    await request(page).getByRole('button', { name: 'Fermer' }).click();
    await expect(request(page)).toHaveCount(0);
    await expect(headline(page)).toBeFocused();
    expect(Math.abs((await anchor.boundingBox())!.y - yBefore)).toBeLessThanOrEqual(1);

    // Outside Fleet, the day still counts verifications.
    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    await expect(today(page)).toHaveAccessibleName('Aujourd’hui 7 pour toi');
    await expect(today(page)).toHaveAccessibleDescription('Touche 0 Deux demandes ne sont pas dans ce relevé.');
    expect(rig.chat.state.dispatches).toBe(seededDispatches);
  },
);

test(
  'G2 · a late source is said once, above every space, and the menu opens its diagnostics',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    const rig = await open(
      page,
      (b) => {
        makeQuiet(b);
        b.desktop.agents = [];
        b.desktop.missions = [];
        b.sources = [{ name: 'github', stale: true, readAt: '2026-12-15T09:12:00Z' }];
      },
      true,
      true,
      { eligible: false, now: Date.parse('2026-12-15T10:00:00Z') },
    );
    rig.chat.reads.set('feed', 1200);
    await page.reload();

    const main = page.getByRole('main');
    // Force >= 36px scroll inside Fleet.
    seedNineTurns(rig.chat);
    await rig.refresh();
    await main.evaluate((el) => {
      el.scrollTop = 36;
    });

    // The line stays under the bar while what is under it scrolls, in every space.
    const late = page.locator('[data-part=late]');
    const says = 'GitHub ne répond plus depuis 10:12. L’état des PR peut dater.';
    for (const key of ['1', 'p', '3'] as const) {
      await main.focus();
      await page.keyboard.press(key);
      await main.evaluate((el) => {
        el.scrollTop = 36;
      });
      await expect(late).toHaveText(says);
      await expect(late).toBeInViewport({ ratio: 1 });
      const [bar, line, reading] = await Promise.all(
        [page.getByRole('banner'), late, page.locator('[data-part=split] > :first-child')].map(async (el) => (await el.boundingBox())!),
      );
      expect(line.y).toBeCloseTo(bar.y + bar.height, 0);
      expect(reading.y).toBeCloseTo(line.y + line.height, 0);
      // Once: nothing under it says it again.
      await expect(main.getByText(/github/i).filter({ hasText: /ne répond plus|à vérifier|à actualiser/ })).toHaveCount(0);
      // Connected all the same: nothing stops the owner, and the button says the source that is late.
      await fresh(page, 'GitHub ne répond plus depuis 10:12');
      await expect(source(page).locator('[data-part=late-dot]')).toBeVisible();
    }

    // The dot keeps its distance from the name, on a phone too, where both stand in the head of the day.
    await page.keyboard.press('0');
    for (const width of [360, 390, 1280]) {
      await page.setViewportSize({ width, height: 800 });
      const at = await source(page).locator('[data-part=late-dot]').evaluate((mark) => {
        const name = mark.nextElementSibling!;
        return {
          gap: name.getBoundingClientRect().left - mark.getBoundingClientRect().right,
          cut: name.scrollWidth > name.clientWidth,
        };
      });
      expect(at, width + ' px').toEqual({ gap: 8, cut: false });
    }

    // The menu of the bar opens the whole diagnostic, and gives the focus back.
    await source(page).focus();
    await page.keyboard.press('Enter');
    await page.getByRole('menuitem', { name: 'Diagnostic' }).press('Enter');
    const dialog = page.getByRole('dialog', { name: 'Diagnostic' });
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('Connecté');
    await expect(dialog).toContainText('GitHub');
    await expect(dialog).toContainText('À actualiser');
    await expect(dialog).toContainText('10:12');
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(source(page)).toBeFocused();
  },
);

test(
  'G2 · distinguishes confirmed idle, partial/stale, pause, and disconnected with preserved local draft',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    let mode: 'idle' | 'partial' | 'paused' = 'idle';
    const rig = await open(
      page,
      (b) => {
        makeQuiet(b);
        b.sources = [{ name: 'github', stale: false, readAt: b.at }];
        b.desktop.agents = [];
        b.desktop.missions = [];
        b.threads.items = [];
        b.prs!.requests = [];
        b.prs!.read = mode === 'partial' ? 2 : 3;
        b.prs!.total = 3;
        b.paused = mode === 'paused';
      },
      true,
      true,
      { eligible: false },
    );

    // What the menu says beside « Actualiser », and what the whole diagnostic concludes.
    const dialog = page.getByRole('dialog', { name: 'Diagnostic' });
    const lateDot = source(page).locator('[data-part=late-dot]');
    const diagnosed = async (detail: string, idle: boolean) => {
      await source(page).click();
      await expect(page.getByRole('menuitem', { name: /^Actualiser/ })).toHaveText('Actualiser' + detail);
      await page.getByRole('menuitem', { name: 'Diagnostic' }).click();
      await expect(dialog).toBeVisible();
      await expect(dialog.getByText(/Repos confirmé/)).toHaveCount(idle ? 1 : 0);
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
    };

    // 1. Confirmed idle.
    await fresh(page, 'tout est à jour');
    await expect(lateDot).toHaveCount(0);
    await diagnosed('à jour', true);

    // 2. Partial readout (connected, NOT idle). The menu says it, no line does: it could stay for days.
    mode = 'partial';
    await rig.refresh();
    await fresh(page, 'relevé partiel');
    await expect(lateDot).toBeVisible();
    await expect(page.locator('[data-part=late]')).toBeEmpty();
    await diagnosed('relevé partiel', false);

    // 3. Paused (NOT idle).
    mode = 'paused';
    await rig.refresh();
    await fresh(page, 'en pause');
    await expect(stopped(page)).toHaveText('Fleet est en pause, rien ne part.');
    await diagnosed('en pause', false);

    // 4. Disconnected with local draft preserved.
    mode = 'idle';
    await rig.refresh();
    const input = composer(page);
    const draft = 'Brouillon à conserver hors ligne';
    await input.fill(draft);

    rig.state.offline = true;
    await rig.refresh();
    await expect(stopped(page)).toHaveText(/^Hors connexion depuis .+\. Ton brouillon est gardé\.Réessayer$/);
    await expect(source(page)).toHaveAccessibleName(/^Source Fleet : Ce poste, hors connexion depuis /);
    await expect(lateDot).toBeVisible();
    await expect(input).toHaveValue(draft);

    // Diagnostics dialog confirms local draft preservation and error guidance.
    await tool(page, 'Diagnostic');
    await expect(dialog).toContainText('Hors connexion');
    await expect(dialog.getByText(/Repos confirmé/)).toHaveCount(0);
    await expect(dialog.getByText('À jour', { exact: true })).toHaveCount(0);
    await expect(dialog).toContainText('Brouillon local conservé');
    await page.keyboard.press('Escape');

    // Recover online -> draft still intact, returns to confirmed idle.
    rig.state.offline = false;
    await stopped(page).getByRole('button', { name: 'Réessayer' }).click();
    await expect(stopped(page).getByRole('button')).toHaveCount(0);
    await fresh(page, 'tout est à jour');
    await diagnosed('à jour', true);
    await expect(input).toHaveValue(draft);
  },
);

for (const [width, height, colorScheme] of [
  [900, 650, 'dark'],
  [1280, 1000, 'light'],
  [1680, 910, 'dark'],
] as const) {
  test(
    `G2 · contrast, neutral focus, reduced motion, no overflow at ${width}x${height} (${colorScheme})`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.setViewportSize({ width, height });
      await page.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
      let arrived = false;
      const rig = await open(
        page,
        (b) => {
          if (arrived) makeMixed(b);
          else makeQuiet(b);
          b.sources = [{ name: 'github', stale: true }];
        },
        true,
        true,
        { eligible: width < 1200 },
      );

      seedNineTurns(rig.chat);
      await rig.refresh();
      const main = page.getByRole('main');
      // The board refresh can finish before the separate conversation read.
      await expect(main.locator('[data-part=message]')).toHaveCount(9);
      await afterWorkspaceResize(page);
      const wide = width >= 1200;
      await main.evaluate((el, by) => {
        el.scrollTop = el.scrollHeight - el.clientHeight - by;
      }, wide ? 155 : 480);
      const lastMessage = page.getByRole('button', { name: 'Dernier message' });
      await expect(lastMessage).toBeVisible();
      arrived = true;
      await rig.refresh();
      await expect(page.locator('[data-part=ask-decision] h2')).toBeAttached();
      await expect(page.getByRole('button', { name: 'Continuer' })).toBeAttached();
      await afterWorkspaceResize(page);

      const reach = wide ? request(page).locator('[data-part=door]').first() : recall(page);
      await expect(reach).toBeInViewport({ ratio: 1 });
      await expect(reach).toHaveCSS('transition-duration', '0s');
      await expect(page.locator('[data-part=priority] .appear')).toHaveCSS('animation-name', 'none');
      await expect(lastMessage).toBeVisible();
      const latest = (await lastMessage.boundingBox())!;
      const column = (await page.locator('[data-part=transcript]').boundingBox())!;
      expect(latest.x + latest.width <= column.x || latest.x >= column.x + column.width).toBe(true);
      expect(latest.x).toBeGreaterThanOrEqual(0);
      expect(latest.x + latest.width).toBeLessThanOrEqual(width);
      if (wide) await expect(recall(page)).toHaveCount(0);
      else {
        const line = (await reach.boundingBox())!;
        expect(line.y).toBeGreaterThanOrEqual(latest.y + latest.height);
        expect(line.y + line.height).toBeLessThanOrEqual((await composer(page).boundingBox())!.y);
      }
      expect(await filled(page)).toEqual([]);
      expect(await faint(page, 'texts')).toEqual([]);
      expect(await faint(page, 'outlines')).toEqual([]);

      for (const locator of [reach, source(page)]) {
        await locator.focus();
        await page.keyboard.press('Shift+Tab');
        await page.keyboard.press('Tab');
        await expect(locator).toBeFocused();
        expect(await focusMark(page, locator)).toMatchObject({ ring: { width: 2 }, asked: { width: 2, ink: true } });
        const box = (await locator.boundingBox())!;
        expect(box.width).toBeGreaterThan(24);
        expect(box.x + box.width).toBeLessThanOrEqual(width + 1);
      }

      // Diagnostics dialog meets text & outline contrast and Escape restores focus cleanly.
      await tool(page, 'Diagnostic');
      await expect(page.getByRole('dialog', { name: 'Diagnostic' })).toBeVisible();
      expect(await faint(page, 'texts')).toEqual([]);
      expect(await faint(page, 'outlines')).toEqual([]);
      await page.keyboard.press('Escape');
      await expect(source(page)).toBeFocused();

      await page.keyboard.press('Tab');
      const overflow = await page.evaluate(() =>
        Math.max(
          document.documentElement.scrollWidth - innerWidth,
          document.querySelector('main')!.scrollWidth - document.querySelector('main')!.clientWidth,
        ),
      );
      expect(overflow).toBeLessThanOrEqual(1);
    },
  );
}

test('G2 · offline reflects a saved decision even without a conversation draft', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { eligible: false });
  await page.locator('[data-part=ask-decision]').getByRole('radio', { name: /Griser/ }).check();
  await expect(composer(page)).toHaveValue('');
  rig.state.offline = true;
  await rig.refresh();
  await expect(stopped(page)).toContainText('Hors connexion depuis');
  await expect(stopped(page)).toContainText('Ton brouillon est gardé.');
});

test('G2 · a pending receipt prevents confirmed idle even after the decision disappears', { tag: '@flow' }, async ({ page }) => {
  let cleared = false;
  const rig = await open(page, (board) => {
    if (!cleared) return;
    makeQuiet(board);
    board.desktop.agents = [];
    board.desktop.missions = [];
    board.threads.items = [];
    board.prs!.requests = [];
  }, true, true, { eligible: false });
  await page.locator('[data-part=ask-decision]').getByRole('radio', { name: /Griser/ }).check();
  await page.evaluate(() => {
    const key = Object.keys(localStorage).find((key) => key.endsWith(':draft') && key.includes(':decision:'))!;
    localStorage.setItem(key.replace(/:draft$/, ':pending'), '1-2-3-4');
  });
  const held = rig.holdRequest('decision');
  cleared = true;
  await page.reload();
  await expect(page.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
  await tool(page, 'Diagnostic');
  await expect(page.getByRole('dialog', { name: 'Diagnostic' })).toBeVisible();
  await expect(page.getByRole('dialog').getByText(/Repos confirmé/)).toHaveCount(0);
  held.release('offline');
});

for (const [mode, keyboard, holdDetail] of [
  ['keyboard', true, false],
  ['mouse', false, false],
  ['keyboard with late detail', true, true],
  ['mouse as detail arrives', false, true],
] as const) {
  test(`G4 · on one page a line above the field brings back what waits, by ${mode}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 650 });
    let arrived = false;
    const rig = await open(page, b => arrived ? makeMixed(b) : makeQuiet(b), true, true, {
      prepare: chat => {
        chat.decisions.item.text = 'Quelle option retenir ? ' + 'Voici les conséquences pour les utilisateurs. '.repeat(85);
      },
    });
    seedNineTurns(rig.chat);
    await rig.refresh();
    const input = composer(page);
    const anchor = page.getByText('Documentation', { exact: true });
    await expect(page.locator('[data-part=message]')).toHaveCount(9);
    await input.fill('Continuer demain.');
    const main = page.getByRole('main');
    await anchor.evaluate(el => el.scrollIntoView({ block: 'end' }));
    await expect(anchor).toBeInViewport({ ratio: 1 });
    await expect(headline(page)).not.toBeInViewport();
    const y = (await anchor.boundingBox())!.y;
    const detail = holdDetail ? rig.holdRequest('decision') : null;
    arrived = true;
    await rig.refresh();
    const line = recall(page);
    await expect(line).toHaveText('Huit décisions et quatre vérifications t’attendent.');
    await expect(line).toBeInViewport({ ratio: 1 });
    expect(Math.abs((await anchor.boundingBox())!.y - y)).toBeLessThanOrEqual(1);
    if (keyboard) await line.press('Enter');
    else if (!detail) await line.click();
    if (detail) {
      await main.evaluate((el, jump) => {
        const observer = new MutationObserver(() => {
          if (!el.querySelector('[data-part=ask-decision] h2')?.textContent?.includes('Quelle option retenir')) return;
          observer.disconnect();
          if (jump) document.querySelector<HTMLElement>('[data-part=recall]')!.click();
        });
        observer.observe(el, { subtree: true, childList: true, characterData: true });
      }, !keyboard);
      detail.release(rig.chat.decisions.handle({ decision: { epoch: rig.state.epoch, id: 'group' } }));
    }
    await expect(request(page).locator('h2')).toHaveText('Quelle option retenir ?');
    await afterWorkspaceResize(page);
    const shown = async () => {
      await expect(headline(page)).toBeFocused();
      await expect(request(page).locator('h2')).toBeInViewport({ ratio: 1 });
      await expect(line).toHaveCount(0);
      const gap = await page.locator('[data-part=opening]').evaluate(
        (el) => el.getBoundingClientRect().top - el.closest('main')!.getBoundingClientRect().top,
      );
      expect(Math.abs(gap)).toBeLessThanOrEqual(1);
      await expect(input).toHaveValue('Continuer demain.');
    };
    await shown();

    await main.evaluate((el) => (el.scrollTop = 0));
    await expect(line).toBeInViewport({ ratio: 1 });
    if (keyboard) await line.press('Enter');
    else await line.click();
    await shown();
  });
}

test('T1 · restored decisions are still announced on disconnect after reload', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { eligible: false });
  await expect(composer(page)).toHaveAttribute('placeholder', 'Préparer un brouillon…');
  const choice = page.locator('[data-part=ask-decision]').getByRole('radio', { name: /Griser/ });
  await choice.check();
  await page.reload();
  await expect(choice).toBeChecked();
  rig.state.offline = true;
  await rig.refresh();
  await expect(stopped(page)).toContainText('Ton brouillon est gardé.');
});
