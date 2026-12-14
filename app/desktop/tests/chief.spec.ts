import { expect, test, type Page } from '@playwright/test';
import { filled, journal, open } from './rig';
import { personal } from './personal';

const nav = (page: Page) => page.getByRole('navigation', { name: 'Espaces' });
const askCard = (page: Page) => page.locator('[data-part=ask-decision]');
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });

for (const [dialogue, decisions, chiefActions] of [
  [true, true, true],
  [true, true, false],
  [true, false, false],
  [false, true, false],
  [false, false, false],
] as const) {
  test(
    `AC-1 · capability matrix dialogue=${dialogue} decisions=${decisions} chiefActions=${chiefActions}`,
    { tag: '@flow' },
    async ({ page }) => {
      await open(
        page,
        (b) => {
          b.desktop.chiefActions = chiefActions;
        },
        dialogue,
        decisions,
      );
      await expect(nav(page).getByRole('button')).toHaveText([/^Fleet/, /^Mes PR/, /^Reviews/]);
      if (dialogue) {
        await expect(composer(page)).toBeVisible();
        await expect(
          page.getByText(
            chiefActions ? 'Chief of Staff · actions techniques actives' : 'Chief of Staff · conseil',
          ),
        ).toBeVisible();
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
          profiles: [
            { id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', effort: 'medium', default: true },
            { id: 'plan-opus-high', provider: 'claude', model: 'claude-opus-5-5', effort: 'high', default: false },
            { id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false },
            { id: 'coordinator-glm', provider: 'pi', model: 'zai/glm-5.3', effort: 'high', default: false },
          ],
        } as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    const trigger = page.getByRole('button', { name: 'Choisir le provider et le modèle' });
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
