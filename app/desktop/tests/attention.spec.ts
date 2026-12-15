import { expect, test, type Page } from '@playwright/test';
import { afterWorkspaceResize, attention, faint, filled, open, seedMessages, warm } from './rig';
import { personal } from './personal';
import type { Reading } from '../src/desktop';

const nav = (page: Page) => page.getByRole('navigation', { name: 'Espaces' });
const statusBar = (page: Page) => page.locator('[data-part=status]');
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
  'G2 · nine turns scrolled up 155px with incoming queue while typing keeps anchor, focus, draft, cue, one-action jump and 1px return even after header changes',
  { tag: '@flow' },
  async ({ page }) => {
    const now = Date.parse('2026-12-15T10:00:00Z');
    await page.clock.install({ time: now });
    await page.setViewportSize({ width: 1280, height: 800 });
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
    await expect(page.locator('[data-part=offscreen-priority]')).toHaveCount(0);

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

    // Observe status announcements during incoming queue refresh (must not spam role="status").
    await page.evaluate(() => {
      const host = window as Window & { __statusMutations?: number };
      host.__statusMutations = 0;
      const status = document.querySelector('[data-part=status] [role=status]');
      if (!status) return;
      const obs = new MutationObserver(() => {
        host.__statusMutations = (host.__statusMutations ?? 0) + 1;
      });
      obs.observe(status, { childList: true, characterData: true, subtree: true });
    });

    const yBefore = (await anchor.boundingBox())!.y;

    // 8 decisions + uncertain outcome + blocked + trust + omitted arrive on an automatic poll while typing.
    arrived = true;
    await page.clock.fastForward(5100);
    await expect(page.locator('[data-part=ask-decision]')).toBeAttached();
    await page.waitForTimeout(100);

    // Anchor must not drift, focus must stay in composer (not stolen), draft must be untouched.
    const yAfterArrival = (await anchor.boundingBox())!.y;
    expect(Math.abs(yAfterArrival - yBefore)).toBeLessThanOrEqual(1);
    await expect(input).toBeFocused();
    await page.keyboard.type(' Suite.');
    await expect(input).toHaveValue(draft + ' Suite.');

    // A second unchanged poll must still not announce anything on role="status".
    await page.clock.fastForward(5100);
    const mutations = await page.evaluate(
      () => (window as Window & { __statusMutations?: number }).__statusMutations ?? 0,
    );
    expect(mutations).toBe(0);

    // Preserve typography (16px messages, 19px question) and bottom follow button.
    const msgSize = await page
      .locator('[data-part=message] .reading-copy p')
      .last()
      .evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(msgSize).toBe(16);
    await expect(page.getByRole('button', { name: 'Dernier message' })).toBeVisible();

    // Outside-Fleet tab dot must stay absent inside Fleet.
    await expect(nav(page).locator('[data-part=dot]')).toHaveCount(0);

    // Passive actionable off-screen cue appears inside Fleet with 8 decisions, uncertain effect and omissions.
    const cue = page.locator('[data-part=offscreen-priority]');
    await expect(cue).toBeVisible();
    await expect(cue).toContainText('8 décisions');
    await expect(cue).toContainText(/incertain/i);
    await expect(cue).toContainText('+1 hors relevé');
    await expect(cue).not.toHaveAttribute('role', 'status');

    // One action jumps straight to priority and exposes return to reading.
    await cue.click();
    await expect(page.locator('[data-part=ask-decision]')).toBeInViewport();
    const questionSize = await page
      .locator('[data-part=priority] h2')
      .first()
      .evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(questionSize).toBe(19);
    await expect(cue).toHaveCount(0);
    const back = page.locator('[data-part=return-reading]');
    await expect(back).toBeVisible();

    // Change content above the transcript significantly (expand verifications disclosure).
    const disclosure = page.locator('[data-part=verifications] details summary');
    await disclosure.click();
    await expect(page.locator('[data-part=verifications] details')).toHaveAttribute('open', '');

    // Return via keyboard to exact reading text within 1 CSS px and restore composer focus & draft.
    await back.focus();
    await page.keyboard.press('Enter');
    await expect(back).toHaveCount(0);
    const yAfterReturn = (await anchor.boundingBox())!.y;
    expect(Math.abs(yAfterReturn - yBefore)).toBeLessThanOrEqual(1);
    await expect(input).toBeFocused();
    await expect(input).toHaveValue(draft + ' Suite.');
    await expect(cue).toBeVisible();

    // A disclosure can resize above the bookmark in the same frame as the return.
    // Wait for the workspace observer before asserting the final position.
    await cue.click();
    await expect(back).toBeVisible();
    await page.evaluate(() => {
      document.querySelector<HTMLElement>('[data-part=verifications] details summary')!.click();
      document.querySelector<HTMLElement>('[data-part=return-reading]')!.click();
    });
    await expect(back).toHaveCount(0);
    await page.waitForTimeout(100);
    expect(Math.abs((await anchor.boundingBox())!.y - yBefore)).toBeLessThanOrEqual(1);
    await expect(input).toBeFocused();

    // Returning to bottom follow still works cleanly.
    await page.getByRole('button', { name: 'Dernier message' }).click();
    const gap = await main.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);
    expect(gap).toBeLessThanOrEqual(2);
    expect(rig.chat.state.dispatches).toBe(seededDispatches);
    expect(rig.chat.decisions.calls).toHaveLength(0);
  },
);

test(
  'G2 · verifications alone off-screen surface an amber cue, one-action reach and 1px return',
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
    await main.evaluate((el) => {
      el.scrollTop -= 155;
    });
    const yBefore = (await anchor.boundingBox())!.y;

    arrived = true;
    await rig.refresh();
    await page.waitForTimeout(150);

    expect(Math.abs((await anchor.boundingBox())!.y - yBefore)).toBeLessThanOrEqual(1);

    const cue = page.locator('[data-part=offscreen-priority]');
    await expect(cue).toBeVisible();
    await expect(cue).toContainText(/incertain/i);
    await expect(cue).toContainText('+2 hors relevé');
    // Verifications alone must NEVER use orange (--attention); amber (--warning) only.
    expect(await attention(page)).toEqual([]);
    expect(await warm(page)).toEqual({ priority: 0, others: [] });

    // One action reaches verifications and focuses its heading.
    await cue.click();
    const verif = page.locator('[data-part=verifications]');
    await expect(verif).toBeInViewport();
    await expect(verif).toContainText('Envoi Slack incertain');

    // Keyboard Shift+Tab or focus return button restores exact text within 1 CSS px.
    const back = page.locator('[data-part=return-reading]');
    await expect(back).toBeVisible();
    await back.focus();
    await page.keyboard.press('Enter');
    expect(Math.abs((await anchor.boundingBox())!.y - yBefore)).toBeLessThanOrEqual(1);

    // Outside Fleet, tab dot still signals verifications.
    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    await expect(nav(page).locator('[data-part=dot]')).toBeVisible();
    await expect(nav(page).getByRole('button', { name: 'Fleet', exact: true })).toHaveAccessibleDescription(
      'Vérifications en attente',
    );
    expect(rig.chat.state.dispatches).toBe(seededDispatches);
  },
);

test(
  'G2 · stale source stays visible after 36px scroll in all spaces without duplicate banners and opens diagnostics',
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

    // Connection and source freshness remain separate and both visible in viewport.
    await expect(statusBar(page).getByRole('status')).toHaveText('Connecté');
    const freshness = statusBar(page).locator('[data-part=freshness]');
    await expect(freshness).toBeVisible();
    await expect(freshness).toBeInViewport();
    await expect(freshness).toContainText(/actualiser · github/i);

    // No duplicate scrolling stale banner inside main.
    await expect(main.getByText(/github à vérifier/)).toHaveCount(0);

    // Remains visible after scrolling in Mes PR and Reviews too.
    for (const key of ['p', '2'] as const) {
      await main.focus();
      await page.keyboard.press(key);
      await main.evaluate((el) => {
        el.scrollTop = 36;
      });
      await expect(statusBar(page).getByRole('status')).toHaveText('Connecté');
      await expect(freshness).toBeInViewport();
      await expect(freshness).toContainText(/actualiser · github/i);
    }

    // Clear diagnostic inspection dialog from persistent bar.
    const trigger = statusBar(page).locator('[data-part=diagnostics-trigger]');
    await trigger.focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('dialog', { name: 'Diagnostic' });
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('Connecté');
    await expect(dialog).toContainText('github');
    await expect(dialog).toContainText('À actualiser');
    await expect(dialog).toContainText('10:12');
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(trigger).toBeFocused();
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

    const status = statusBar(page).getByRole('status');
    const freshness = statusBar(page).locator('[data-part=freshness]');

    // 1. Confirmed idle.
    await expect(status).toHaveText('Connecté');
    await expect(freshness).toContainText(/Repos confirmé/i);

    // 2. Partial readout (connected, NOT idle).
    mode = 'partial';
    await rig.refresh();
    await expect(status).toHaveText('Connecté');
    await expect(freshness).toContainText(/Relevé partiel/i);
    await expect(freshness).not.toContainText(/Repos confirmé/i);

    // 3. Paused (NOT idle).
    mode = 'paused';
    await rig.refresh();
    await expect(status).toHaveText('Fleet en pause');
    await expect(freshness).toContainText(/Lecture en pause/i);
    await expect(freshness).not.toContainText(/Repos confirmé/i);

    // 4. Disconnected with local draft preserved.
    mode = 'idle';
    await rig.refresh();
    const input = composer(page);
    const draft = 'Brouillon à conserver hors ligne';
    await input.fill(draft);

    rig.state.offline = true;
    await rig.refresh();
    await expect(status).toHaveText('Connexion interrompue');
    await expect(statusBar(page)).toContainText('Nouvel essai automatique');
    await expect(statusBar(page)).toContainText('Brouillon local conservé');
    await expect(freshness).not.toContainText(/Repos confirmé/i);
    await expect(input).toHaveValue(draft);

    // Diagnostics dialog confirms local draft preservation and error guidance.
    await statusBar(page).locator('[data-part=diagnostics-trigger]').click();
    const dialog = page.getByRole('dialog', { name: 'Diagnostic' });
    await expect(dialog).toContainText('Connexion interrompue');
    await expect(dialog.getByText('À jour', { exact: true })).toHaveCount(0);
    await expect(dialog).toContainText('Brouillon local conservé');
    await page.keyboard.press('Escape');

    // Recover online -> draft still intact, returns to confirmed idle.
    rig.state.offline = false;
    await rig.refresh();
    await expect(status).toHaveText('Connecté');
    await expect(freshness).toContainText(/Repos confirmé/i);
    await expect(input).toHaveValue(draft);
  },
);

for (const [width, height, colorScheme] of [
  [900, 650, 'dark'],
  [1280, 800, 'light'],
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
        { eligible: false },
      );

      seedNineTurns(rig.chat);
      await rig.refresh();
      const main = page.getByRole('main');
      // The board refresh can finish before the separate conversation read.
      await expect(main.locator('[data-part=message]')).toHaveCount(9);
      await afterWorkspaceResize(page);
      await main.evaluate((el) => {
        el.scrollTop -= 155;
      });
      const lastMessage = page.getByRole('button', { name: 'Dernier message' });
      await expect(lastMessage).toBeVisible();
      arrived = true;
      await rig.refresh();
      await expect(page.locator('[data-part=ask-decision] h2')).toBeAttached();
      await afterWorkspaceResize(page);

      const cue = page.locator('[data-part=offscreen-priority]');
      await expect(cue).toBeVisible();
      await expect(cue).toHaveCSS('transition-duration', '0s');
      const box = (await cue.boundingBox())!;
      const reading = (await main.boundingBox())!;
      expect(box.y >= reading.y + reading.height - 1 || box.y + box.height <= reading.y + 1).toBe(true);
      await expect(lastMessage).toBeVisible();
      const latest = (await lastMessage.boundingBox())!;
      const column = (await page.locator('[data-part=transcript]').boundingBox())!;
      expect(latest.x + latest.width <= column.x || latest.x >= column.x + column.width).toBe(true);
      expect(latest.x).toBeGreaterThanOrEqual(0);
      expect(latest.x + latest.width).toBeLessThanOrEqual(width);
      expect(await filled(page)).toEqual(['Continuer']);
      expect(await faint(page, 'texts')).toEqual([]);
      expect(await faint(page, 'outlines')).toEqual([]);

      // Neutral focus ring on offscreen cue and diagnostics trigger.
      const ink = await page.evaluate(() => getComputedStyle(document.body).color);
      await page.getByRole('button', { name: 'Actualiser', exact: true }).focus();
      for (const locator of [cue, statusBar(page).locator('[data-part=diagnostics-trigger]')]) {
        await page.keyboard.press('Tab');
        await expect(locator).toBeFocused();
        await expect(locator).toHaveCSS('outline-style', 'solid');
        await expect(locator).toHaveCSS('outline-color', ink);
        const box = await locator.evaluate((el) => {
          const rect = el.getBoundingClientRect();
          return { width: rect.width, right: rect.right, ring: parseFloat(getComputedStyle(el).outlineWidth) };
        });
        expect(box.ring).toBeGreaterThanOrEqual(2);
        expect(box.width).toBeGreaterThan(24);
        expect(box.right).toBeLessThanOrEqual(width + 1);
      }

      // Diagnostics dialog meets text & outline contrast and Escape restores focus cleanly.
      const trigger = statusBar(page).locator('[data-part=diagnostics-trigger]');
      await trigger.click();
      await expect(page.getByRole('dialog', { name: 'Diagnostic' })).toBeVisible();
      expect(await faint(page, 'texts')).toEqual([]);
      expect(await faint(page, 'outlines')).toEqual([]);
      await page.keyboard.press('Escape');
      await expect(trigger).toBeFocused();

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
  await expect(statusBar(page)).toContainText('Connexion interrompue');
  await expect(statusBar(page)).toContainText('Brouillon local conservé');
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
  await expect(statusBar(page)).not.toContainText('Repos confirmé');
  held.release('offline');
});

for (const [mode, keyboard, holdDetail] of [
  ['keyboard', true, false],
  ['mouse', false, false],
  ['keyboard with late detail', true, true],
  ['mouse as detail arrives', false, true],
] as const) {
  test(`G4 · one screen into a long decision, return once by ${mode}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 650 });
    let arrived = false;
    const rig = await open(page, b => arrived ? makeMixed(b) : makeQuiet(b), true, true, {
      eligible: false,
      prepare: chat => {
        chat.decisions.item.text = 'Quelle option retenir ? ' + 'Voici les conséquences pour les utilisateurs. '.repeat(85);
      },
    });
    seedNineTurns(rig.chat);
    await rig.refresh();
    const input = composer(page);
    const anchor = page.getByText('Documentation', { exact: true });
    await expect(anchor).toBeInViewport();
    await input.fill('Continuer demain.');
    const main = page.getByRole('main');
    await main.evaluate(el => el.scrollTop -= 155);
    const y = (await anchor.boundingBox())!.y;
    const detail = holdDetail ? rig.holdRequest('decision') : null;
    arrived = true;
    await rig.refresh();
    const cue = page.locator('[data-part=offscreen-priority]');
    await expect(cue).toContainText('8 décisions');
    if (keyboard) await cue.press('Enter');
    else if (!detail) await cue.click();
    if (detail) {
      // The detail can arrive immediately before or after the jump. In both
      // cases scroll down a screen before ResizeObserver sees the new height.
      await main.evaluate((el, jump) => {
        const observer = new MutationObserver(() => {
          if (!el.querySelector('[data-part=priority] h2')?.textContent?.includes('Quelle option retenir')) return;
          observer.disconnect();
          if (jump) document.querySelector<HTMLElement>('[data-part=offscreen-priority]')!.click();
          el.scrollTop += el.clientHeight;
        });
        observer.observe(el, { subtree: true, childList: true, characterData: true });
      }, !keyboard);
      detail.release(rig.chat.decisions.handle({ decision: { epoch: rig.state.epoch, id: 'group' } }));
    }
    await expect(page.locator('[data-part=priority] h2').first()).toContainText('Quelle option retenir');
    if (!detail) await main.evaluate(el => el.scrollTop += el.clientHeight);
    await afterWorkspaceResize(page);
    expect(await main.evaluate(el => Math.abs(el.scrollTop - el.clientHeight))).toBeLessThanOrEqual(1);
    const back = page.getByRole('button', { name: 'Revenir à la lecture' });
    await expect(back).toBeInViewport({ ratio: 1 });
    await expect(cue).toHaveCount(0);
    if (keyboard) await back.press('Enter');
    else await back.click();
    await expect(input).toBeFocused();
    await expect(input).toHaveValue('Continuer demain.');
    await expect(cue).toBeInViewport();
    expect(Math.abs((await anchor.boundingBox())!.y - y)).toBeLessThanOrEqual(1);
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
  await expect(statusBar(page)).toContainText('Brouillon local conservé');
});
