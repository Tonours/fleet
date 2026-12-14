import { expect, test, type Page } from '@playwright/test';
import { filled, journal, open } from './rig';
import { personal } from './personal';
import { syntheticEligibleCapability, unverifiedMessageCapability } from './scenario';

const nav = (page: Page) => page.getByRole('navigation', { name: 'Espaces' });
const askCard = (page: Page) => page.locator('[data-part=ask-decision]');
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });

for (const [dialogue, decisions, messageAvailable] of [
  [true, true, true],
  [true, true, false],
  [true, false, false],
  [false, true, false],
  [false, false, false],
] as const) {
  test(
    `AC-1 · capability matrix dialogue=${dialogue} decisions=${decisions} messageAvailable=${messageAvailable}`,
    { tag: '@flow' },
    async ({ page }) => {
      await open(
        page,
        (b) => {
          b.desktop.chiefActions = messageAvailable;
          b.desktop.messageCapability = messageAvailable
            ? syntheticEligibleCapability
            : unverifiedMessageCapability;
        },
        dialogue,
        decisions,
        { eligible: messageAvailable },
      );
      await expect(nav(page).getByRole('button')).toHaveText([/^Fleet/, /^Mes PR/, /^Reviews/]);
      if (dialogue) {
        await expect(composer(page)).toBeVisible();
        await expect(page.getByText('Chief of Staff · conseil')).toHaveCount(0);
        if (messageAvailable) {
          await expect(page.getByText('Chief of Staff · actions actives')).toBeVisible();
          await expect(page.getByText('Chief of Staff · actions techniques actives')).toBeVisible();
        } else {
          await expect(page.getByText('Chief of Staff · actions actives')).toHaveCount(0);
          await expect(page.getByText('Chief of Staff · actions techniques actives')).toHaveCount(0);
          await expect(page.locator('[data-part=message-unavailable]')).toBeVisible();
          await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
        }
      } else {
        await expect(composer(page)).toHaveCount(0);
        await expect(
          page.getByText(/La conversation avec Fleet n’est pas activée|Les décisions et la conversation ne sont pas disponibles/),
        ).toBeVisible();
      }
      if (decisions) {
        await expect(askCard(page)).toBeVisible();
      } else {
        await expect(askCard(page)).toHaveCount(0);
        await expect(page.locator('[data-part=readonly-decision]')).toBeVisible();
      }
    },
  );
}

test('AC-2 · key-paired OptionPreview keeps the right PNG when recommended moves from index 1 to 0', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { compare: true });
  // In scenario.ts, options are ['grey', 'hide'] with renders for both.
  // Flip recommended to 'hide' (originally index 1) and verify its OptionPreview stays paired with 'hide'.
  rig.chat.decisions.item.recommended = 'hide';
  await page.reload();
  const options = askCard(page).locator('[data-part=option]');
  await expect(options.nth(0)).toContainText('Masquer le bouton');
  await expect(options.nth(0)).toContainText('Recommandé');
  await expect(options.nth(1)).toContainText('Griser le bouton Exporter');

  const zoomButtons = askCard(page).getByRole('button', { name: /^Agrandir ·/ });
  await expect(zoomButtons).toHaveCount(2);
  await expect(zoomButtons.nth(0)).toHaveAccessibleName('Agrandir · Masquer le bouton');
  await expect(zoomButtons.nth(1)).toHaveAccessibleName('Agrandir · Griser le bouton Exporter');

  const imgs = askCard(page).locator('img');
  await expect(imgs).toHaveCount(2);
  const hideRender = rig.chat.decisions.item.renders!.find((r) => r.key === 'hide')!.png!;
  const greyRender = rig.chat.decisions.item.renders!.find((r) => r.key === 'grey')!.png!;
  await expect(imgs.nth(0)).toHaveAttribute('src', 'data:image/png;base64,' + hideRender);
  await expect(imgs.nth(1)).toHaveAttribute('src', 'data:image/png;base64,' + greyRender);
});

test('AC-2 · scoped keyboard shortcuts (1-9, Arrow, Enter) stay inside AskDecisionCard and never leak', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(
    page,
    (b) => {
      b.needsYou.questions.items = [b.needsYou.questions.items[0]];
    },
    true,
    true,
  );
  // Make it a single-question decision so Enter submits directly.
  const original = rig.chat.handle;
  rig.chat.handle = (q) => {
    if (q.answer) {
      return {
        state: 'committed',
        operation: q.answer.operation,
        id: q.answer.id,
        committed: '2026-12-14T12:00:00Z',
        recipients: [{ thread: 't1', label: 'Agent', state: 'delivered' }],
      } as unknown as ReturnType<typeof original>;
    }
    const reply = original(q);
    if (q.decision && 'id' in q.decision && reply && typeof reply === 'object' && 'questions' in reply) {
      const detail = structuredClone(reply) as { questions: unknown[] };
      detail.questions = [detail.questions[0]];
      return detail as unknown as typeof reply;
    }
    return reply;
  };
  await page.reload();
  await expect(askCard(page).getByRole('button', { name: 'Envoyer la réponse' })).toBeDisabled();

  // ADR 0046: while actionable AskDecisionCard is visible, Envoyer is outline and card CTA is filled (at most 1 filled CTA).
  expect(await filled(page)).toEqual(['Envoyer la réponse']);

  // Typing digits `1`, `2`, `p` inside Chief composer MUST NOT trigger option hotkeys or tab navigation.
  await composer(page).fill('12p');
  await expect(composer(page)).toHaveValue('12p');
  await expect(nav(page).locator('[aria-current=page]')).toHaveAccessibleName('Fleet');
  await expect(askCard(page).getByRole('radio', { checked: true })).toHaveCount(0);

  // Focusing an option inside AskDecisionCard: pressing `2` picks option 2 (NOT Reviews tab!), pressing `3` opens Autre….
  await askCard(page).getByRole('radio').first().focus();
  await page.keyboard.press('2');
  await expect(nav(page).locator('[aria-current=page]')).toHaveAccessibleName('Fleet');
  await expect(askCard(page).getByRole('radio').nth(1)).toBeChecked();

  // Pressing `3` activates inline `Autre…` and focuses its textarea; typing `12p` in `Autre…` writes literally!
  await page.keyboard.press('3');
  const otherBox = askCard(page).getByRole('textbox', { name: /Autre réponse/ });
  await expect(otherBox).toBeFocused();
  await otherBox.type('12p custom');
  await expect(otherBox).toHaveValue('12p custom');
  await expect(nav(page).locator('[aria-current=page]')).toHaveAccessibleName('Fleet');

  // ArrowUp returns to option 2 and Enter submits the single-question decision directly!
  await askCard(page).getByRole('radio').first().focus();
  await page.keyboard.press('ArrowDown');
  await expect(askCard(page).getByRole('radio').nth(1)).toBeChecked();
  await page.keyboard.press('Enter');
  await expect(askCard(page).getByText('Réponses enregistrées')).toBeVisible();
});

test('AC-2 · non-actionable escalation renders read-only card and hands ADR 0046 CTA to composer', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = [
        {
          ...b.needsYou.questions.items[0],
          actionable: false,
          text: 'Impossible de relancer 4 threads Failed sur api',
        },
      ];
    },
    true,
    true,
  );
  await expect(askCard(page)).toHaveCount(0);
  const ro = page.locator('[data-part=readonly-decision]');
  await expect(ro).toBeVisible();
  await expect(ro).toContainText('Impossible de relancer 4 threads Failed sur api');
  // Composer owns the single filled CTA when no actionable decision is active.
  expect(await filled(page)).toEqual(['Envoyer']);
  await ro.getByRole('button', { name: 'En parler au Chief' }).click();
  await expect(page.locator('[data-part=reference-chip]')).toContainText('Impossible de relancer');
  await expect(composer(page)).toBeFocused();
});

test('AC-4 · Mes PR and Reviews attach a dismissible canonical reference chip and prepend it on send', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true, true);
  const calls = journal(rig.chat);

  // From Mes PR → En parler à Fleet.
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'En parler à Fleet' }).click();
  await expect(nav(page).locator('[aria-current=page]')).toHaveAccessibleName('Fleet');
  const chip = page.locator('[data-part=reference-chip]');
  await expect(chip).toContainText('Réf · PR #42 · atelier/portail');

  // Dismissing clears the chip cleanly.
  await chip.getByRole('button', { name: 'Retirer la référence' }).click();
  await expect(chip).toHaveCount(0);

  // From Reviews → En parler à Fleet → send with canonical header.
  await page.getByRole('main').focus();
  await page.keyboard.press('2');
  await page.getByRole('button', { name: 'En parler à Fleet' }).first().click();
  await expect(chip).toContainText('Réf · Review');

  await composer(page).fill('Peux-tu vérifier ce point ?');
  await composer(page).press('Enter');
  await expect(chip).toHaveCount(0);
  const sent = calls.filter((c) => c.message).at(-1)!.message!;
  expect(sent.message).toMatch(/^Réf : review:[^\n]+\n\nPeux-tu vérifier ce point \?$/);
});

test('Live streaming displays thinking and tool steps while pending and collapses them when answered', { tag: '@flow' }, async ({ page }) => {
  let stepPhase: 'pending' | 'answered' = 'pending';
  let tick = 0;
  const rig = await open(
    page,
    (b) => {
      b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
      b.needsYou.questions.items = [];
    },
    true,
    true,
  );
  const original = rig.chat.handle;
  rig.chat.handle = (q) => {
    const reply = original(q);
    if (q.conversation && reply && typeof reply === 'object' && 'turns' in reply) {
      const pageData = structuredClone(reply) as { turns: Record<string, unknown>[] };
      pageData.turns = [
        {
          seq: 1,
          operation: 'live-op',
          message: 'Quel est l’état de la flotte ?',
          sent: '2026-12-14T12:00:00Z',
          state: stepPhase,
          reply: stepPhase === 'answered' ? 'Tout est **au vert**.' : null,
          finished: stepPhase === 'answered' ? '2026-12-14T12:00:08Z' : null,
          live:
            stepPhase === 'pending'
              ? {
                  steps: [
                    { id: 't1', kind: 'thinking', title: 'Réflexion', detail: 'Je vérifie la topologie.', status: 'done' },
                    { id: 'tool1', kind: 'tool', title: '$ fleet topo', detail: '3 threads actifs', status: 'running' },
                  ],
                  text: 'Analyse en cours : **3 threads**',
                }
              : null,
          steps:
            stepPhase === 'answered'
              ? [
                  { id: 't1', kind: 'thinking', title: 'Réflexion', detail: 'Je vérifie la topologie.', status: 'done' },
                  { id: 'tool1', kind: 'tool', title: '$ fleet topo', detail: '3 threads actifs', status: 'done' },
                ]
              : null,
        },
      ];
      return pageData as unknown as typeof reply;
    }
    return reply;
  };
  await rig.refresh();

  // While pending: live steps and partial Markdown text render directly in the turn.
  const steps = page.locator('[data-part=turn-steps]');
  await expect(steps).toBeVisible();
  await expect(steps).toContainText('Je vérifie la topologie.');
  await expect(steps).toContainText('$ fleet topo');
  await expect(page.locator('[data-part=message]')).toContainText('Analyse en cours : 3 threads');

  // Once answered: steps collapse into a disclosure above the final Markdown reply.
  stepPhase = 'answered';
  await expect(page.getByText('Tout est au vert.')).toBeVisible({ timeout: 5000 });
  const summary = page.locator('summary', { hasText: /Étapes · 1 réflexion · 1 action/ });
  await expect(summary).toBeVisible();
  await summary.click();
  await expect(page.locator('[data-part=turn-steps]')).toContainText('$ fleet topo');
});

test(
  'T3 Code composer · zero focus rings, auto-grow without resize handle, file upload & drag-and-drop',
  { tag: '@flow' },
  async ({ page }) => {
    await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = true;
      },
      true,
      true,
    );
    const input = composer(page);
    await input.click();
    await page.keyboard.press('Tab');
    await input.focus();

    const styles = await page.evaluate(() => {
      const form = document.querySelector('[data-part=composer] form')!;
      const ta = document.querySelector('[data-part=composer] textarea')!;
      const fs = getComputedStyle(form);
      const ts = getComputedStyle(ta);
      return {
        formOutline: fs.outlineStyle,
        taOutline: ts.outlineStyle,
        resize: ts.resize,
      };
    });
    expect(styles).toEqual({ formOutline: 'none', taOutline: 'none', resize: 'none' });

    // Attach files via the file picker input (image + log file).
    const fileInput = page.locator('input[type=file]');
    const tinyPng = Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      'base64',
    );
    await fileInput.setInputFiles([
      { name: 'capture.png', mimeType: 'image/png', buffer: tinyPng },
      { name: 'debug.log', mimeType: 'text/plain', buffer: Buffer.from('error: timeout') },
    ]);

    const chips = page.locator('[data-part=attachment-chip]');
    await expect(chips).toHaveCount(2);
    await expect(chips.nth(0).locator('img')).toBeVisible();
    await expect(chips.nth(1)).toContainText('debug.log');

    // Drag-and-drop another file onto the composer area.
    await page.evaluate(() => {
      const dt = new DataTransfer();
      dt.items.add(new File(['console.log(1)'], 'snippet.ts', { type: 'text/plain' }));
      const form = document.querySelector('[data-part=composer] form')!;
      form.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt }));
      form.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt }));
    });
    await expect(chips).toHaveCount(3);
    await expect(chips.nth(2)).toContainText('snippet.ts');

    // Remove one attachment chip.
    await page.getByRole('button', { name: 'Retirer snippet.ts' }).click();
    await expect(chips).toHaveCount(2);

    // Send with text + 2 attachments -> renders clean attachment chips in user bubble without raw paths.
    await input.fill('Regarde cette capture et ce log.');
    await input.press('Enter');
    const bubble = page.locator('[data-part=message]').last();
    await expect(bubble).toContainText('Regarde cette capture et ce log.');
    await expect(bubble.locator('[data-part=sent-attachment]')).toHaveCount(2);
    await expect(bubble.locator('[data-part=sent-attachment] img')).toBeVisible();
    await expect(bubble).toContainText('debug.log');
    await expect(bubble).not.toContainText('/tmp/fleet-test-attachments');
  },
);

test(
  'Provider & model selector · lists fleet.toml profiles across Claude, Codex, and Pi and sends chosen profile',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = true;
      },
      true,
      true,
    );
    const sentProfiles: Array<string | undefined> = [];
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) {
        sentProfiles.push((q.message as { profile?: string }).profile);
      }
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        return {
          ...reply,
          available: true,
          messageCapability: syntheticEligibleCapability,
          profiles: [
            { id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', effort: 'medium', default: true, messageCapability: syntheticEligibleCapability },
            { id: 'plan-opus-high', provider: 'claude', model: 'claude-opus-5-5', effort: 'high', default: false, messageCapability: syntheticEligibleCapability },
            { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, messageCapability: syntheticEligibleCapability },
            { id: 'coordinator-glm', provider: 'pi', model: 'zai/glm-5.3', effort: 'high', default: false, messageCapability: syntheticEligibleCapability },
          ],
        } as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    const trigger = page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
    await expect(trigger).toBeVisible();
    await expect(trigger).toContainText('Claude');
    await expect(trigger).toContainText('sonnet-5-5');

    await trigger.click();
    const menu = page.getByRole('listbox', { name: 'Profils Fleet' });
    await expect(menu).toBeVisible();
    await expect(menu).toContainText('Claude');
    await expect(menu).toContainText('Codex');
    await expect(menu).toContainText('Pi');

    await menu.getByRole('option', { name: /gpt-6\.2-sol/ }).click();
    await expect(trigger).toContainText('Codex');
    await expect(trigger).toContainText('gpt-6.2-sol');

    // Selection persists across reload.
    await page.reload();
    await expect(trigger).toContainText('Codex');
    await expect(trigger).toContainText('gpt-6.2-sol');

    await composer(page).fill('Analyse cette architecture');
    await composer(page).press('Enter');
    await expect.poll(() => sentProfiles).toEqual(['sol']);
  },
);

const tinyPngBase64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

async function attemptAttachmentStaging(page: Page) {
  const fileInput = page.locator('input[type=file]');
  await expect(fileInput).toBeDisabled();
  await page.evaluate(() => {
    const dt = new DataTransfer();
    dt.items.add(new File(['hidden-content'], 'hidden.png', { type: 'image/png' }));
    const input = document.querySelector<HTMLInputElement>('input[type=file]')!;
    input.files = dt.files;
    input.dispatchEvent(new Event('change', { bubbles: true }));

    const dropDt = new DataTransfer();
    dropDt.items.add(new File(['drop-content'], 'dropped.txt', { type: 'text/plain' }));
    const form = document.querySelector('[data-part=composer] form')!;
    form.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dropDt }));
    form.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dropDt }));
    form.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dropDt }));

    const ta = document.querySelector('[data-part=composer] textarea')!;
    const paste = new ClipboardEvent('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(paste, 'clipboardData', {
      value: { files: [new File(['paste-content'], 'pasted.png', { type: 'image/png' })] },
    });
    ta.dispatchEvent(paste);
  });
}

for (const [label, cap, legacyDesktop, legacyPage] of [
  ['missing capability with legacy booleans true', undefined, true, true],
  ['unknown capability version 2 with available true', { version: 2, available: true }, true, true],
  [
    'inconsistent capability available true with reason',
    { version: 1, available: true, reason: 'isolationUnverified' },
    true,
    true,
  ],
  [
    'inconsistent legacy page available false with capability true',
    { version: 1, available: true },
    true,
    false,
  ],
  [
    'inconsistent legacy desktop chiefActions false with capability true',
    { version: 1, available: true },
    false,
    true,
  ],
] as const) {
  test(`S0a · fail closed on ${label}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = legacyDesktop;
        b.desktop.messageCapability = cap;
      },
      true,
      true,
    );
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        const next: Record<string, unknown> = { ...(reply as Record<string, unknown>), available: legacyPage };
        if (cap !== undefined) next.messageCapability = cap;
        else delete next.messageCapability;
        return next as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    await expect(page.getByText('Chief of Staff · actions actives')).toHaveCount(0);
    await expect(page.getByText('Chief of Staff · actions techniques actives')).toHaveCount(0);
    await expect(page.getByText('Chief of Staff · conseil')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    await expect(page.locator('[data-part=message-unavailable]')).toBeVisible();
    await expect(page.locator('[data-part=composer]')).not.toContainText('Configure un profil');

    await composer(page).fill('Ne dois pas partir');
    await composer(page).press('Enter');
    await attemptAttachmentStaging(page);

    expect(rig.chat.state.dispatches).toBe(0);
    expect(rig.attachmentsSaved).toHaveLength(0);
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(0);
    await expect(composer(page)).toHaveValue('Ne dois pas partir');
  });
}

test(
  'S0a · all profiles disabled (isolationUnverified): inspect profiles with keyboard focus, readable reason at 900px, zero dispatches or attachment writes',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 720 });
    const unverified = { version: 1, available: false, reason: 'isolationUnverified' };
    const rig = await open(
      page,
      (b) => {
        b.desktop.chiefActions = false;
        b.desktop.messageCapability = unverified;
      },
      true,
      true,
    );
    rig.chat.turns.push({
      seq: 1,
      operation: 'hist-1',
      conversation: 'global',
      previous: 0,
      message: 'Historique existant',
      recipient: 'chief-of-staff',
      sent: Date.parse('2026-12-14T11:00:00Z'),
      state: 'answered',
      reply: 'Réponse historique conservée.',
      finished: Date.parse('2026-12-14T11:00:05Z'),
    });
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        return {
          ...reply,
          available: false,
          messageCapability: unverified,
          profiles: [
            { id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', effort: 'medium', default: true, messageCapability: unverified },
            { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, messageCapability: unverified },
            { id: 'pi-glm', provider: 'pi', model: 'zai/glm-5.3', effort: 'high', default: false, messageCapability: unverified },
          ],
        } as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    // History, decisions and draft editing remain intact.
    await expect(page.getByText('Réponse historique conservée.')).toBeVisible();
    await expect(askCard(page)).toBeVisible();
    await expect(page.getByText('Chief of Staff · actions actives')).toHaveCount(0);
    await expect(page.getByText('Chief of Staff · conseil')).toHaveCount(0);

    // One unobtrusive readable reason near the composer, not clipped at 900px, no misleading setup copy.
    const notice = page.locator('[data-part=message-unavailable]');
    await expect(notice).toBeVisible();
    await expect(notice).toContainText(/isolation/i);
    await expect(page.locator('[data-part=composer]')).not.toContainText('Configure un profil');
    const geometry = await notice.evaluate((el) => ({
      overflowX: el.scrollWidth - el.clientWidth,
      overflowY: el.scrollHeight - el.clientHeight,
      textOverflow: getComputedStyle(el).textOverflow,
    }));
    expect(geometry.overflowX).toBeLessThanOrEqual(1);
    expect(geometry.overflowY).toBeLessThanOrEqual(1);
    expect(geometry.textOverflow).not.toBe('ellipsis');

    // Profile picker stays visible and keyboard-accessible with visible focus outline.
    const trigger = page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
    await expect(trigger).toBeVisible();
    await expect(trigger).toBeEnabled();
    await trigger.focus();
    // Simulate keyboard focus (Tab into trigger) to exercise :focus-visible.
    await composer(page).focus();
    await page.keyboard.press('Tab');
    const triggerOutline = await trigger.evaluate((el) => {
      const s = getComputedStyle(el);
      return { style: s.outlineStyle, width: parseFloat(s.outlineWidth) };
    });
    expect(triggerOutline.style).not.toBe('none');
    expect(triggerOutline.width).toBeGreaterThanOrEqual(1);

    await page.keyboard.press('Enter');
    const menu = page.getByRole('listbox', { name: 'Profils Fleet' });
    await expect(menu).toBeVisible();
    await expect(menu).toContainText('Claude');
    await expect(menu).toContainText('Codex');
    await expect(menu).toContainText('Pi');
    await expect(menu).toContainText(/isolation non vérifiée/i);

    await page.keyboard.press('ArrowDown');
    const focusedOption = page.locator('[role=option]:focus');
    await expect(focusedOption).toBeVisible();
    const optOutline = await focusedOption.evaluate((el) => {
      const s = getComputedStyle(el);
      return { style: s.outlineStyle, width: parseFloat(s.outlineWidth) };
    });
    expect(optOutline.style).not.toBe('none');
    expect(optOutline.width).toBeGreaterThanOrEqual(1);

    // Escape closes the picker and returns focus to trigger.
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(trigger).toBeFocused();

    // Draft editing works, but Enter and all attachment staging paths do nothing.
    await composer(page).fill('Brouillon conservé');
    await composer(page).press('Enter');
    await attemptAttachmentStaging(page);
    expect(rig.chat.state.dispatches).toBe(0);
    expect(rig.attachmentsSaved).toHaveLength(0);
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(0);
    await expect(composer(page)).toHaveValue('Brouillon conservé');
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
  },
);

test(
  'S0a · stale stored profile ID never falls back to default or first profile, stays target-scoped, and offers keyboard recovery',
  { tag: '@flow' },
  async ({ page }) => {
    const eligible = { version: 1, available: true };
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = true;
        b.desktop.messageCapability = eligible;
      },
      true,
      true,
    );
    const sentProfiles: Array<string | undefined> = [];
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) sentProfiles.push((q.message as { profile?: string }).profile);
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        return {
          ...reply,
          available: true,
          messageCapability: eligible,
          profiles: [
            { id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', effort: 'medium', default: true, messageCapability: eligible },
            { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, messageCapability: eligible },
          ],
        } as unknown as typeof reply;
      }
      return reply;
    };
    await page.evaluate(() => {
      localStorage.setItem('fleet:dialogue:local:profile', 'removed-codex');
      localStorage.setItem('fleet:dialogue:macbook-work:profile', 'remote-only');
    });
    await page.reload();

    const trigger = page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
    await expect(trigger).toBeVisible();
    await expect(trigger).toContainText('removed-codex');
    await expect(page.locator('[data-part=message-unavailable]')).toContainText(/mémorisé|introuvable|configuré/i);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();

    // Must not silently fall back or stage files.
    await composer(page).fill('Doit rester en brouillon');
    await composer(page).press('Enter');
    await attemptAttachmentStaging(page);
    expect(sentProfiles).toEqual([]);
    expect(rig.chat.state.dispatches).toBe(0);
    expect(rig.attachmentsSaved).toHaveLength(0);

    // Recover via keyboard from the profile picker back to default.
    await trigger.focus();
    await page.keyboard.press('Enter');
    const menu = page.getByRole('listbox', { name: 'Profils Fleet' });
    await expect(menu).toBeVisible();
    const resetOption = menu.getByRole('option', { name: /Revenir au profil par défaut/ });
    await expect(resetOption).toBeVisible();
    await resetOption.click();
    await expect(trigger).toBeFocused();
    await expect(trigger).toContainText('Claude');

    // Target scoping preserved for macbook-work.
    const stored = await page.evaluate(() => ({
      local: localStorage.getItem('fleet:dialogue:local:profile'),
      remote: localStorage.getItem('fleet:dialogue:macbook-work:profile'),
    }));
    expect(stored).toEqual({ local: null, remote: 'remote-only' });

    // Now sending succeeds with the eligible default profile.
    await composer(page).press('Enter');
    await expect.poll(() => sentProfiles).toEqual(['chief']);
  },
);

test(
  'S0a · noDefaultProfile does not fall back to profiles[0], while explicit eligible selection works',
  { tag: '@flow' },
  async ({ page }) => {
    const noDefault = { version: 1, available: false, reason: 'noDefaultProfile' };
    const eligible = { version: 1, available: true };
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = false;
        b.desktop.messageCapability = noDefault;
      },
      true,
      true,
    );
    const sentProfiles: Array<string | undefined> = [];
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) sentProfiles.push((q.message as { profile?: string }).profile);
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        return {
          ...reply,
          available: false,
          messageCapability: noDefault,
          profiles: [
            { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, messageCapability: eligible },
          ],
        } as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    await expect(page.locator('[data-part=message-unavailable]')).toContainText(/profil par défaut/i);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    await composer(page).fill('Ne doit pas prendre profiles[0]');
    await composer(page).press('Enter');
    expect(sentProfiles).toEqual([]);

    // Explicitly choosing the eligible profile allows sending.
    await page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }).click();
    await page.getByRole('option', { name: /gpt-6\.2-sol/ }).click();
    await composer(page).press('Enter');
    await expect.poll(() => sentProfiles).toEqual(['sol']);
  },
);

test(
  'S0a · rejected message keeps private reads, history, decisions and draft intact',
  { tag: '@flow' },
  async ({ page }) => {
    const eligible = { version: 1, available: true };
    const rig = await open(
      page,
      (b) => {
        b.desktop.chiefActions = true;
        b.desktop.messageCapability = eligible;
      },
      true,
      true,
    );
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) return 'rejected';
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        return { ...reply, available: true, messageCapability: eligible } as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    await composer(page).fill('Brouillon après refus');
    await composer(page).press('Enter');
    await expect(page.getByRole('alert')).toContainText(/Envoi refusé/i);
    // Private reads stay open: composer, decisions and return recap remain mounted.
    await expect(composer(page)).toHaveValue('Brouillon après refus');
    await expect(askCard(page)).toBeVisible();
    await expect(page.getByText('Lecture seule')).toHaveCount(0);
  },
);

test(
  'S0a · receipt recovery after lost ack preserves newer substring draft ("dossier" vs "Classe le dossier") even with absent capability and paused daemon',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.paused = true;
        b.desktop.chiefActions = false;
        delete b.desktop.messageCapability;
      },
      true,
      true,
    );
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        const next: Record<string, unknown> = { ...(reply as Record<string, unknown>), available: false };
        delete next.messageCapability;
        return next as unknown as typeof reply;
      }
      return reply;
    };
    const calls = journal(rig.chat);
    const op = 'op-lost-ack-1';
    const pendingMessage = {
      epoch: rig.state.epoch,
      conversation: 'global',
      operation: op,
      previous: 0,
      message: 'Classe le dossier',
    };
    rig.chat.turns.push({
      seq: 1,
      operation: op,
      conversation: 'global',
      previous: 0,
      message: 'Classe le dossier',
      recipient: 'chief-of-staff',
      sent: Date.parse('2026-12-14T11:30:00Z'),
      state: 'answered',
      reply: 'Dossier classé.',
      finished: Date.parse('2026-12-14T11:30:04Z'),
    });
    const key = `fleet:dialogue:local:${rig.state.epoch}:global`;
    await page.evaluate(
      ([k, pending]) => {
        localStorage.setItem(k + ':pending', pending);
        localStorage.setItem(k + ':draft', 'dossier');
      },
      [key, JSON.stringify(pendingMessage)],
    );
    await page.reload();

    // Read-only operation recovery completes despite absent capability and paused daemon.
    await expect(page.getByText('Dossier classé.')).toBeVisible();
    await expect(page.getByText('Envoi à vérifier')).toHaveCount(0);
    // Newer substring draft MUST survive intact.
    await expect(composer(page)).toHaveValue('dossier');
    const after = await page.evaluate((k) => ({
      pending: localStorage.getItem(k + ':pending'),
      draft: localStorage.getItem(k + ':draft'),
    }), key);
    expect(after).toEqual({ pending: null, draft: 'dossier' });
    expect(calls.filter((c) => c.operation)).toHaveLength(1);
    expect(calls.filter((c) => c.message)).toHaveLength(0);
  },
);

test(
  'S0a · receipt recovery clears exact original draft with quoted reference and attachments without persisting file contents',
  { tag: '@flow' },
  async ({ page }) => {
    const eligible = { version: 1, available: true };
    const unverified = { version: 1, available: false, reason: 'isolationUnverified' };
    let capabilityMode: 'eligible' | 'unverified' = 'eligible';
    const rig = await open(
      page,
      (b) => {
        personal(b);
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = capabilityMode === 'eligible';
        b.desktop.messageCapability =
          capabilityMode === 'eligible' ? eligible : unverified;
      },
      true,
      true,
    );
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      const reply = original(q);
      if (q.conversation && reply && typeof reply === 'object') {
        return {
          ...reply,
          available: capabilityMode === 'eligible',
          messageCapability: capabilityMode === 'eligible' ? eligible : unverified,
        } as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    // Attach a PR reference from Mes PR.
    await nav(page).getByRole('button', { name: /^Mes PR/ }).click();
    await page.getByRole('button', { name: 'En parler à Fleet' }).click();
    const chip = page.locator('[data-part=reference-chip]');
    await expect(chip).toContainText('Réf · PR #42');

    // Stage an image attachment and type a quoted draft.
    await page.locator('input[type=file]').setInputFiles([
      { name: 'screen.png', mimeType: 'image/png', buffer: Buffer.from(tinyPngBase64, 'base64') },
    ]);
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(1);
    const draftText = '> Extrait cité\n\nClasse le dossier';
    await composer(page).fill(draftText);

    // Simulate lost acknowledgement after server commits the turn; fail the initial auto-check once so
    // the uncertain recovery banner stays visible until we flip capability to unavailable and click Verify.
    rig.chat.state.failAck = true;
    const lookup = rig.holdRequest('operation');
    await composer(page).press('Enter');
    await expect(page.getByText('Envoi à vérifier')).toBeVisible();

    const key = `fleet:dialogue:local:${rig.state.epoch}:global`;
    const storedPending = await page.evaluate((k) => localStorage.getItem(k + ':pending'), key);
    expect(storedPending).toBeTruthy();
    // File contents (base64) must NEVER be persisted in localStorage.
    expect(storedPending).not.toContain(tinyPngBase64);

    // Even if capability now becomes unavailable, read-only recovery succeeds and clears the exact original draft & ref.
    capabilityMode = 'unverified';
    rig.chat.state.failAck = false;
    await expect.poll(lookup.waiting).toBe(true);
    lookup.release('timeout');
    await expect(page.getByText(/Lecture à vérifier/)).toBeVisible();
    await page.getByRole('button', { name: 'Vérifier l’envoi' }).click();
    await expect(page.getByText('Envoi à vérifier')).toHaveCount(0);
    await expect(composer(page)).toHaveValue('');
    await expect(chip).toHaveCount(0);
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(0);
    await expect(page.locator('[data-part=message-unavailable]')).toBeVisible();
    expect(rig.chat.state.dispatches).toBe(1);
  },
);

test('keyboard navigation keeps long profile lists inside a short window', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 420 });
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
  }, true, true, { eligible: false });
  const handle = rig.chat.handle;
  rig.chat.handle = (query) => {
    const result = handle(query);
    if (!query.conversation || !result || typeof result !== 'object') return result;
    return {
      ...result,
      profiles: Array.from({ length: 16 }, (_, i) => ({
        id: 'profil-' + i,
        model: 'modèle-' + i,
        provider: 'claude',
        default: i === 0,
        messageCapability: rig.chat.state.messageCapability,
      })),
    };
  };
  await page.reload();
  const picker = page.locator('[data-part=profile-picker] button').first();
  await picker.focus();
  await page.keyboard.press('Enter');
  const menu = page.getByRole('listbox', { name: 'Profils Fleet' });
  await expect(menu).toBeVisible();
  for (const [key, index] of [['End', 15], ['Home', 0]] as const) {
    await page.keyboard.press(key);
    const option = menu.getByRole('option').nth(index);
    await expect(option).toBeFocused();
    await expect(option).toBeInViewport({ ratio: 0.99, timeout: 1500 });
  }
  await page.keyboard.press('Escape');
  await expect(picker).toBeFocused();
  expect(rig.chat.state.dispatches).toBe(0);
});
