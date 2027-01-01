import { expect, test, type Page } from '@playwright/test';
import {
  about,
  afterWorkspaceResize,
  attention,
  awake,
  choose,
  faint,
  filled,
  focusMark,
  headline,
  here,
  journal,
  offered,
  open,
  openCheck,
  request,
  scrolls,
  seeChecks,
  seedMessages,
  sends,
  stopped,
  tinted,
  today,
  visit,
} from './rig';
import { personal } from './personal';
import {
  syntheticDefaultIdentity,
  syntheticEligibleCapability,
  syntheticFingerprint,
  syntheticProfileOption,
  unverifiedMessageCapability,
} from './scenario';

const askCard = (page: Page) => page.locator('[data-part=ask-decision]');
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
/** Reads `gap` px above the end. With columns the question stays in view over what is read. */
async function readAt(page: Page, gap: number) {
  await page.getByRole('main').evaluate((el, gap) => { el.scrollTop = el.scrollHeight - el.clientHeight - gap; }, gap);
  await page.clock.runFor(200);
}
/** The list shows before the focus moves off its button. Until then the button gets the keys, and drops End. */
const profilesHoldFocus = (page: Page) =>
  expect(page.getByRole('listbox', { name: 'Profils Fleet' }).getByRole('option').first()).toBeFocused();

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
      await expect(today(page)).toBeVisible();
      await offered(page, ['Fleet', 'Mes PR', 'Reviews']);
      if (dialogue) {
        await expect(composer(page)).toBeVisible();
        // Only what is wrong is said. A field with nothing above it sends.
        await expect(page.getByText('Chief of Staff ·')).toHaveCount(0);
        await composer(page).fill('Point rapide');
        if (messageAvailable) {
          await expect(stopped(page)).toHaveCount(0);
          await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeEnabled();
        } else {
          await expect(stopped(page)).toBeVisible();
          await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
        }
      } else {
        await expect(composer(page)).toHaveCount(0);
        await expect(stopped(page)).toHaveText(
          decisions ? 'La conversation n’est pas activée sur ce poste.' : 'Lecture seule sur ce poste.',
        );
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

for (const [width, where] of [[1280, '#side-pane'], [900, '[data-part=ask-decision]']] as const)
test(`AC-2 · key-paired images keep the right PNG when recommended moves from index 1 to 0, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width, height: 820 });
  const rig = await open(page, undefined, true, true, { compare: true });
  // In scenario.ts, options are ['grey', 'hide'] with renders for both.
  // Flip recommended to 'hide' (originally index 1) and verify its image stays paired with 'hide'.
  rig.chat.decisions.item.recommended = 'hide';
  await page.reload();
  const options = askCard(page).locator('[data-part=option]');
  await expect(options.nth(0)).toContainText('Masquer le bouton');
  await expect(options.nth(0)).toContainText('Conseillé');
  await expect(options.nth(1)).toContainText('Griser le bouton Exporter');

  // With columns they are beside the answers, on one page each one is over its answer.
  await expect(page.locator('main img, #side-pane img')).toHaveCount(2);
  const zoomButtons = page.locator(where).getByRole('button', { name: /^Agrandir ·/ });
  await expect(zoomButtons).toHaveCount(2);
  await expect(zoomButtons.nth(0)).toHaveAccessibleName('Agrandir · Masquer le bouton');
  await expect(zoomButtons.nth(1)).toHaveAccessibleName('Agrandir · Griser le bouton Exporter');

  const imgs = page.locator(where).locator('img');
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
  await expect(askCard(page).getByRole('button', { name: 'Choisis une réponse' })).toBeDisabled();

  expect(await filled(page)).toEqual([]);

  // Typing digits `1`, `2`, `p` inside Chief composer MUST NOT trigger option hotkeys or tab navigation.
  await composer(page).fill('12p');
  await expect(composer(page)).toHaveValue('12p');
  await expect(here(page)).toHaveAccessibleName('Fleet');
  await expect(askCard(page).getByRole('radio', { checked: true })).toHaveCount(0);
  expect(await filled(page)).toEqual(['Envoyer']);

  await askCard(page).getByRole('radio').first().focus();
  await page.keyboard.press('2');
  await expect(here(page)).toHaveAccessibleName('Fleet');
  await expect(askCard(page).getByRole('radio').nth(1)).toBeChecked();
  expect(await filled(page)).toEqual(['Envoyer «\u00a0Masquer le bouton\u00a0»']);

  await page.keyboard.press('3');
  const detail = askCard(page).getByRole('textbox');
  await expect(detail).toBeFocused();
  await detail.pressSequentially('12p custom');
  await expect(detail).toHaveValue('12p custom');
  await expect(here(page)).toHaveAccessibleName('Fleet');

  await askCard(page).getByRole('radio').first().focus();
  await page.keyboard.press('ArrowDown');
  await expect(askCard(page).getByRole('radio').nth(1)).toBeChecked();
  await page.keyboard.press('Enter');
  const told = page.locator('[data-part=answered]');
  await expect(told).toContainText('Masquer le bouton');
  await expect(told).toContainText('12p custom');
  await expect(told).toContainText('C’est transmis à l’agent.');
  await expect(composer(page)).toHaveValue('12p');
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
  await expect(ro).toContainText('Tu ne peux pas y répondre d’ici.');
  expect(await filled(page)).toEqual(['M’en parler']);
  await ro.getByRole('button', { name: 'M’en parler' }).click();
  await expect(about(page)).toHaveText('À propos de « Impossible de relancer 4 threads Failed sur api »');
  await expect(composer(page)).toBeFocused();
  await composer(page).fill('Que faire ?');
  expect(await filled(page)).toEqual(['Envoyer']);
});

test('AC-4 · Mes PR and Reviews say what the message is about, in a line that leaves, and tell it to the Chief', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true, true);
  const calls = journal(rig.chat);

  // From Mes PR → En parler à Fleet.
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'En parler à Fleet' }).click();
  await expect(here(page)).toHaveAccessibleName('Fleet');
  await expect(about(page)).toHaveText('À propos de la PR #42 · atelier/portail');

  await about(page).getByRole('button', { name: 'Retirer, et reprendre ton brouillon' }).click();
  await expect(about(page)).toHaveCount(0);

  // From Reviews → En parler à Fleet → send with canonical header.
  await page.getByRole('main').focus();
  await page.keyboard.press('3');
  await page.locator('[data-part=reviews-desk] button[data-item]').first().click();
  await page.getByRole('button', { name: 'En parler à Fleet' }).first().click();
  await expect(about(page)).toContainText(/À propos de la PR \S+ #\d+/);

  await composer(page).fill('Peux-tu vérifier ce point ?');
  await composer(page).press('Enter');
  await expect(about(page)).toHaveCount(0);
  await expect.poll(() => calls.filter((c) => c.message).at(-1)?.message!.message).toMatch(/^Réf : review:[^\n]+\n\nPeux-tu vérifier ce point \?$/);
});

for (const kept of [true, false])
  test(`a subject opened while a message leaves takes nothing of what is typed ahead, ${kept ? 'once it is received' : 'and nothing when it is refused'}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, personal, true, true);
    const { handle } = rig.chat;
    let answer: (() => void) | undefined;
    rig.chat.handle = (q) =>
      q.message ? (new Promise((done) => (answer = () => done(kept ? handle(q) : 'rejected'))) as never) : handle(q);
    await composer(page).fill('Classe le dossier.');
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
    await composer(page).pressSequentially('Puis préviens-moi.');
    await expect.poll(() => !!answer).toBe(true);

    await visit(page, 'Mes PR');
    await page.getByRole('button', { name: /Affiner les droits/ }).click();
    await page.getByRole('button', { name: 'En parler à Fleet' }).click();
    await expect(composer(page)).toHaveValue('Puis préviens-moi.');
    answer!();
    await expect(about(page)).toHaveText('À propos de la PR #42 · atelier/portail');
    await expect(composer(page)).toHaveValue('');
    await about(page).getByRole('button', { name: 'Retirer, et reprendre ton brouillon' }).click();
    await expect(composer(page)).toHaveValue(kept ? 'Puis préviens-moi.' : 'Classe le dossier.\n\nPuis préviens-moi.');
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
  // A tool takes one line. Its whole command unfolds from there, by keyboard too.
  const tool = steps.locator('details');
  expect((await tool.boundingBox())!.height).toBe(28);
  await expect(tool.getByText('3 threads actifs')).toBeHidden();
  await tool.locator('summary').press('Enter');
  await expect(tool.getByText('3 threads actifs')).toBeVisible();

  // Once answered: steps collapse into a disclosure above the final Markdown reply.
  stepPhase = 'answered';
  await expect(page.getByText('Tout est au vert.')).toBeVisible({ timeout: 5000 });
  const summary = page.locator('summary', { hasText: /Étapes · 1 réflexion · 1 action/ });
  await expect(summary).toBeVisible();
  await summary.click();
  await expect(page.locator('[data-part=turn-steps]')).toContainText('$ fleet topo');
});

test(
  'T3 Code composer · one focus ring, auto-grow without resize handle, file upload & drag-and-drop',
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
    expect(styles).toEqual({ formOutline: 'solid', taOutline: 'none', resize: 'none' });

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
    // The peer and the window share one day: an hour alone.
    await expect(bubble.locator('time').first()).toHaveText(/^\d\d:\d\d$/);
    await expect(bubble.locator('[data-part=sent-attachment]')).toHaveCount(2);
    await expect(bubble.locator('[data-part=sent-attachment] img')).toBeVisible();
    await expect(bubble).toContainText('debug.log');
    await expect(bubble).not.toContainText('/tmp/fleet-test-attachments');
  },
);

test('Sent image thumbnail opens full size and hands the focus back', { tag: '@component' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = [];
      b.desktop.chiefActions = true;
    },
    true,
    true,
  );
  await page.locator('input[type=file]').setInputFiles({
    name: 'capture.png',
    mimeType: 'image/png',
    buffer: Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      'base64',
    ),
  });
  const input = composer(page);
  await input.fill('Voici la capture.');
  await input.press('Enter');

  const thumbnail = page
    .locator('[data-part=message]')
    .last()
    .getByRole('button', { name: 'Agrandir · capture.png' });
  await thumbnail.click();
  const dialog = page.getByRole('dialog', { name: 'capture.png' });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('[data-part=image-preview]')).toHaveAttribute('alt', 'capture.png');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(thumbnail).toBeFocused();

  // The keyboard opens it too, and a click on the backdrop closes it.
  await page.keyboard.press('Enter');
  await expect(dialog).toBeVisible();
  await page.mouse.click(5, 5);
  await expect(dialog).toHaveCount(0);
  await expect(thumbnail).toBeFocused();
});

test(
  'Provider & model selector · lists v2 fleet.toml profiles across Claude, Codex, and Pi and sends bound profile + fingerprint',
  { tag: '@flow' },
  async ({ page }) => {
    const profiles = [
      syntheticProfileOption({ id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', effort: 'medium', default: true, available: true }),
      syntheticProfileOption({ id: 'plan-opus-high', provider: 'claude', model: 'claude-opus-5-5', effort: 'high', default: false, available: true }),
      syntheticProfileOption({ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, available: true }),
      syntheticProfileOption({ id: 'coordinator-glm', provider: 'pi', model: 'zai/glm-5.3', effort: 'high', default: false, available: true }),
      syntheticProfileOption({ id: 'pi-flag', provider: 'pi', model: 'gpt-5', effectiveProvider: 'pi/openai', effort: 'medium', default: false, available: true }),
    ];
    const defaultCap = profiles[0].messageCapability!;
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = true;
        b.desktop.messageCapability = defaultCap;
      },
      true,
      true,
    );
    rig.chat.state.available = true;
    rig.chat.state.messageCapability = defaultCap;
    rig.chat.state.profiles = profiles;
    const sentMessages: Array<{ profile?: string; fingerprint?: string }> = [];
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) {
        sentMessages.push({
          profile: q.message.profile,
          fingerprint: q.message.fingerprint,
        });
      }
      return original(q);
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
    await expect(menu).toContainText('pi/openai');
    // Raw fingerprint must not clutter the UI.
    await expect(menu).not.toContainText('v1:');

    await menu.getByRole('option', { name: /gpt-6\.2-sol/ }).click();
    await expect(trigger).toContainText('Codex');
    await expect(trigger).toContainText('gpt-6.2-sol');

    // Selection persists target-scoped id + fingerprint across reload.
    const stored = await page.evaluate(() => localStorage.getItem('fleet:dialogue:local:profile'));
    expect(JSON.parse(stored!)).toEqual({
      version: 2,
      id: 'sol',
      fingerprint: profiles[2].messageCapability!.profileIdentity!.fingerprint,
    });
    await page.reload();
    await expect(trigger).toContainText('Codex');
    await expect(trigger).toContainText('gpt-6.2-sol');

    await composer(page).fill('Analyse cette architecture');
    await composer(page).press('Enter');
    await expect.poll(() => sentMessages).toEqual([
      { profile: 'sol', fingerprint: profiles[2].messageCapability!.profileIdentity!.fingerprint },
    ]);

    // Selecting a Pi profile sends its id and fingerprint from its effective pi/<provider> identity.
    await trigger.click();
    await page.getByRole('listbox', { name: 'Profils Fleet' }).getByRole('option', { name: /zai\/glm-5\.3/ }).click();
    await expect(composer(page), 'the next letter is for the message').toBeFocused();
    await page.keyboard.type('Vérifie avec Pi');
    await composer(page).press('Enter');
    await expect.poll(() => sentMessages.at(-1)).toEqual({
      profile: 'coordinator-glm',
      fingerprint: profiles[3].messageCapability!.profileIdentity!.fingerprint,
    });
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
  ['legacy capability version 1 with available true', { version: 1, available: true }, true, true],
  ['unknown capability version 3 with available true', { version: 3, available: true, profileIdentity: syntheticDefaultIdentity }, true, true],
  ['v2 available true with missing profileIdentity', { version: 2, available: true }, true, true],
  [
    'v2 available true with malformed fingerprint',
    { version: 2, available: true, profileIdentity: { ...syntheticDefaultIdentity, fingerprint: 'v1:BAD' } },
    true,
    true,
  ],
  [
    'inconsistent capability available true with reason',
    { version: 2, available: true, reason: 'isolationUnverified', profileIdentity: syntheticDefaultIdentity },
    true,
    true,
  ],
  [
    'inconsistent legacy page available false with capability true',
    syntheticEligibleCapability,
    true,
    false,
  ],
  [
    'inconsistent legacy desktop chiefActions false with capability true',
    syntheticEligibleCapability,
    false,
    true,
  ],
  [
    'stale catalog with snapshot and page default fingerprint mismatch',
    {
      version: 2,
      available: true,
      profileIdentity: { ...syntheticDefaultIdentity, fingerprint: syntheticFingerprint('stale-catalog-diff') },
    },
    true,
    true,
  ],
] as const) {
  test(`S0b · fail closed on ${label}`, { tag: '@flow' }, async ({ page }) => {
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

    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    await expect(stopped(page)).toBeVisible();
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
  'S0b · all profiles disabled (v2 isolationUnverified, inline @default, Pi, missing identity/empty model): inspectable with keyboard focus, readable reason at 900px, zero dispatches',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 720 });
    const profiles = [
      syntheticProfileOption({ id: '@default', provider: 'claude', model: 'claude-sonnet-5-5', effort: 'medium', default: true, available: false }),
      syntheticProfileOption({ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, available: false }),
      syntheticProfileOption({ id: 'pi-glm', provider: 'pi', model: 'zai/glm-5.3', effort: 'high', default: false, available: false }),
      syntheticProfileOption({ id: 'pi-empty', provider: 'pi', model: '', default: false, available: false, omitIdentity: true }),
    ];
    const defaultCap = profiles[0].messageCapability!;
    const rig = await open(
      page,
      (b) => {
        b.desktop.chiefActions = false;
        b.desktop.messageCapability = defaultCap;
      },
      true,
      true,
      { eligible: false },
    );
    rig.chat.state.available = false;
    rig.chat.state.messageCapability = defaultCap;
    rig.chat.state.profiles = profiles;
    rig.chat.turns.push({
      seq: 1,
      operation: 'hist-1',
      conversation: 'global',
      previous: 0,
      message: 'Historique existant',
      recipient: 'chief-of-staff',
      sent: Date.parse('2026-12-14T11:00:00Z'),
      state: 'answered',
      reply: 'Réponse historique v92 conservée.',
      finished: Date.parse('2026-12-14T11:00:05Z'),
      profileIdentity: null,
    });
    await page.reload();

    // History (including v92 null-identity receipt), decisions and draft editing remain intact.
    await expect(page.getByText('Réponse historique v92 conservée.')).toBeVisible();
    await expect(askCard(page)).toBeVisible();

    // One unobtrusive readable reason near the composer, not clipped at 900px, no misleading setup copy.
    const notice = stopped(page);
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

    // Profile picker stays visible and keyboard-accessible, and shows that it has the focus.
    const trigger = page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
    await expect(trigger).toBeVisible();
    await expect(trigger).toBeEnabled();
    await composer(page).focus();
    // Past the « + » of the field.
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await expect(trigger).toBeFocused();
    expect(await focusMark(page, trigger)).toMatchObject({ ring: { width: 2 }, asked: { width: 2, ink: true } });

    await page.keyboard.press('Enter');
    const menu = page.getByRole('listbox', { name: 'Profils Fleet' });
    await expect(menu).toBeVisible();
    await expect(menu).toContainText('Claude');
    await expect(menu).toContainText('Codex');
    await expect(menu).toContainText('Pi');
    await expect(menu).toContainText('Modèle non configuré');
    await expect(menu).toContainText(/isolation non vérifiée/i);
    // At this height the entire four-option list fits above the composer.
    expect(await menu.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);

    await profilesHoldFocus(page);
    await page.keyboard.press('ArrowDown');
    const focusedOption = page.locator('[role=option]:focus');
    await expect(focusedOption).toBeVisible();
    expect(await focusMark(page, focusedOption)).toMatchObject({ ring: { width: 2 }, asked: { width: 2, ink: true } });

    // Selecting the empty-model missing-identity profile keeps its reason visible without crashing.
    await menu.getByRole('option', { name: /Modèle non configuré/ }).click();
    await expect(trigger).toContainText('Modèle non configuré');
    await expect(notice).toContainText(/isolation/i);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();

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
  'S0b · bare v1 stored ID, removed profile, and recycled ID all fail closed, stay target-scoped, and allow explicit reselection',
  { tag: '@flow' },
  async ({ page }) => {
    const profiles = [
      syntheticProfileOption({ id: 'chief', provider: 'claude', model: 'claude-sonnet-5-5', effort: 'medium', default: true, available: true }),
      syntheticProfileOption({ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, available: true }),
    ];
    const defaultCap = profiles[0].messageCapability!;
    const solFp = profiles[1].messageCapability!.profileIdentity!.fingerprint;
    const chiefFp = profiles[0].messageCapability!.profileIdentity!.fingerprint;
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = true;
        b.desktop.messageCapability = defaultCap;
      },
      true,
      true,
    );
    rig.chat.state.available = true;
    rig.chat.state.messageCapability = defaultCap;
    rig.chat.state.profiles = profiles;
    const sent: Array<{ profile?: string; fingerprint?: string }> = [];
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) sent.push({ profile: q.message.profile, fingerprint: q.message.fingerprint });
      return original(q);
    };

    // 1. Bare v1 stored ID ("sol") must NOT silently send, even though "sol" exists and is eligible!
    await page.evaluate(() => {
      localStorage.setItem('fleet:dialogue:local:profile', 'sol');
      localStorage.setItem('fleet:dialogue:macbook-work:profile', 'remote-only');
    });
    await page.reload();
    const trigger = page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
    await expect(trigger).toContainText('sol');
    await expect(stopped(page)).toContainText(/sélectionné à nouveau/i);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    await composer(page).fill('Ne part pas sur v1 nu');
    await composer(page).press('Enter');
    await attemptAttachmentStaging(page);
    expect(sent).toEqual([]);
    expect(rig.chat.state.dispatches).toBe(0);

    // Explicitly reselecting "sol" (same ID!) binds v2 id + fingerprint and unblocks sending.
    await trigger.click();
    await page.getByRole('listbox', { name: 'Profils Fleet' }).getByRole('option', { name: /gpt-6\.2-sol/ }).click();
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeEnabled();
    await composer(page).press('Enter');
    await expect.poll(() => sent).toEqual([{ profile: 'sol', fingerprint: solFp }]);

    // 2. Recycled ID ("sol" now points to a different fingerprint): must fail closed and require explicit reselection.
    const recycledSol = syntheticProfileOption({
      id: 'sol',
      provider: 'codex',
      model: 'gpt-6.3-sol',
      effort: 'high',
      default: false,
      available: true,
      fingerprintSeed: 'recycled-sol-v2',
    });
    rig.chat.state.profiles = [profiles[0], recycledSol];
    await page.reload();
    await expect(trigger).toContainText('sol');
    await expect(stopped(page)).toContainText(/changé/i);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    await composer(page).fill('Recyclé bloqué');
    await composer(page).press('Enter');
    expect(sent).toHaveLength(1);

    // Reselecting recycled "sol" confirms the new fingerprint and sends with it.
    await trigger.click();
    await page.getByRole('listbox', { name: 'Profils Fleet' }).getByRole('option', { name: /gpt-6\.3-sol/ }).click();
    await composer(page).press('Enter');
    await expect.poll(() => sent).toHaveLength(2);
    expect(sent[1]).toEqual({
      profile: 'sol',
      fingerprint: recycledSol.messageCapability!.profileIdentity!.fingerprint,
    });

    // Closed, its list still follows the profiles: a letter on its button takes one of those that are there now.
    rig.chat.state.profiles = [profiles[0], recycledSol, syntheticProfileOption({ id: 'zeta', provider: 'pi', model: 'zai/zeta-9', available: true })];
    await rig.refresh();
    await expect(page.getByRole('option', { name: /zeta-9/, includeHidden: true })).toBeAttached();
    await trigger.press('z');
    await expect(trigger).toContainText('zeta-9');

    // 3. Removed profile (bound v2 record whose ID disappeared): recover back to default via keyboard, keeping remote target untouched.
    await page.evaluate((removedJson) => {
      localStorage.setItem('fleet:dialogue:local:profile', removedJson);
    }, JSON.stringify({ version: 2, id: 'removed-codex', fingerprint: syntheticFingerprint('removed-codex') }));
    await page.reload();
    await expect(trigger).toContainText('removed-codex');
    await expect(stopped(page)).toContainText(/plus configuré/i);
    await composer(page).fill('Doit rester en brouillon');
    await composer(page).press('Enter');
    expect(sent).toHaveLength(2);

    await trigger.focus();
    await page.keyboard.press('Enter');
    const menu = page.getByRole('listbox', { name: 'Profils Fleet' });
    await menu.getByRole('option', { name: /Revenir au profil par défaut/ }).click();
    await expect(composer(page)).toBeFocused();
    await expect(trigger).toContainText('Claude');
    const storedTargets = await page.evaluate(() => ({
      local: localStorage.getItem('fleet:dialogue:local:profile'),
      remote: localStorage.getItem('fleet:dialogue:macbook-work:profile'),
    }));
    expect(storedTargets).toEqual({ local: null, remote: 'remote-only' });

    await composer(page).press('Enter');
    await expect.poll(() => sent).toHaveLength(3);
    expect(sent[2]).toEqual({ profile: 'chief', fingerprint: chiefFp });
  },
);

test(
  'S0b · implicit default cannot silently change underneath an active draft',
  { tag: '@flow' },
  async ({ page }) => {
    const firstDefault = syntheticProfileOption({
      id: '@default',
      provider: 'claude',
      model: 'claude-sonnet-5-5',
      effort: 'medium',
      default: true,
      available: true,
      fingerprintSeed: 'implicit-v1',
    });
    const secondDefault = syntheticProfileOption({
      id: '@default',
      provider: 'codex',
      model: 'gpt-6.2-sol',
      effort: 'high',
      default: true,
      available: true,
      fingerprintSeed: 'implicit-v2',
    });
    let current = firstDefault;
    let tick = 0;
    const rig = await open(
      page,
      (b) => {
        b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = true;
        b.desktop.messageCapability = current.messageCapability!;
      },
      true,
      true,
    );
    rig.chat.state.available = true;
    rig.chat.state.messageCapability = firstDefault.messageCapability!;
    rig.chat.state.profiles = [firstDefault];
    const sent: Array<{ profile?: string; fingerprint?: string }> = [];
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) sent.push({ profile: q.message.profile, fingerprint: q.message.fingerprint });
      return original(q);
    };
    await page.reload();

    // User begins typing a draft while implicit default is Claude.
    await composer(page).fill('Ne pas basculer silencieusement vers Codex');

    // Implicit default changes underneath the draft even across tab switch (same ID "@default", different provider/model/fingerprint).
    await visit(page, 'Mes PR');
    current = secondDefault;
    rig.chat.state.messageCapability = secondDefault.messageCapability!;
    rig.chat.state.profiles = [secondDefault];
    await rig.refresh();
    await visit(page, 'Fleet');

    await expect(stopped(page)).toContainText(/profil par défaut a changé/i);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    await composer(page).press('Enter');
    expect(sent).toEqual([]);
    expect(rig.chat.state.dispatches).toBe(0);
    await expect(composer(page)).toHaveValue('Ne pas basculer silencieusement vers Codex');

    // Explicitly choosing the new default confirms it and sends with the new fingerprint.
    const trigger = page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
    await trigger.click();
    await page.getByRole('listbox', { name: 'Profils Fleet' }).getByRole('option', { name: /gpt-6\.2-sol/ }).click();
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeEnabled();
    await composer(page).press('Enter');
    await expect.poll(() => sent).toEqual([
      { profile: '@default', fingerprint: secondDefault.messageCapability!.profileIdentity!.fingerprint },
    ]);
  },
);

test(
  'S0b · noDefaultProfile does not fall back to profiles[0], while explicit eligible v2 selection works',
  { tag: '@flow' },
  async ({ page }) => {
    const noDefault = { version: 2, available: false, reason: 'noDefaultProfile' };
    const sol = syntheticProfileOption({ id: 'sol', provider: 'codex', model: 'gpt-6.2-sol', effort: 'high', default: false, available: true });
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = false;
        b.desktop.messageCapability = noDefault;
      },
      true,
      true,
      { eligible: false },
    );
    rig.chat.state.available = false;
    rig.chat.state.messageCapability = noDefault;
    rig.chat.state.profiles = [sol];
    const sent: Array<{ profile?: string; fingerprint?: string }> = [];
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) sent.push({ profile: q.message.profile, fingerprint: q.message.fingerprint });
      return original(q);
    };
    await page.reload();

    await expect(stopped(page)).toContainText(/profil par défaut/i);
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    await composer(page).fill('Ne doit pas prendre profiles[0]');
    await composer(page).press('Enter');
    expect(sent).toEqual([]);

    // Explicitly choosing the eligible profile allows sending with profile + fingerprint.
    await page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }).click();
    await page.getByRole('option', { name: /gpt-6\.2-sol/ }).click();
    await composer(page).press('Enter');
    await expect.poll(() => sent).toEqual([
      { profile: 'sol', fingerprint: sol.messageCapability!.profileIdentity!.fingerprint },
    ]);
  },
);

test(
  'S0b · rejected message keeps private reads, history, decisions and draft intact',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        b.desktop.chiefActions = true;
        b.desktop.messageCapability = syntheticEligibleCapability;
      },
      true,
      true,
    );
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      if (q.message) return 'rejected';
      return original(q);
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
  'S0b · mismatched immediate receipt preserves pending state, draft, reference and attachments without automatic retry',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        personal(b);
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = true;
        b.desktop.messageCapability = syntheticEligibleCapability;
      },
      true,
      true,
    );
    const original = rig.chat.handle;
    rig.chat.handle = (q) => {
      const reply = original(q);
      if ((q.message || q.operation) && reply && typeof reply === 'object' && 'turn' in reply && reply.turn) {
        return {
          ...reply,
          turn: {
            ...(reply.turn as Record<string, unknown>),
            profileIdentity: {
              ...syntheticDefaultIdentity,
              fingerprint: syntheticFingerprint('wrong-receipt-fingerprint'),
            },
          },
        } as unknown as typeof reply;
      }
      return reply;
    };
    await page.reload();

    await visit(page, 'Mes PR');
    await page.getByRole('button', { name: /Affiner les droits/ }).click();
    await page.getByRole('button', { name: 'En parler à Fleet' }).click();
    await expect(about(page)).toContainText('À propos de la PR #42');

    await page.locator('input[type=file]').setInputFiles([
      { name: 'screen.png', mimeType: 'image/png', buffer: Buffer.from(tinyPngBase64, 'base64') },
    ]);
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(1);
    await composer(page).fill('Brouillon protégé en cas de reçu discordant');
    await composer(page).press('Enter');

    await expect(page.getByText('Envoi à vérifier')).toBeVisible();
    const key = `fleet:dialogue:local:${rig.state.epoch}:global`;
    expect(await page.evaluate((k) => localStorage.getItem(k + ':pending'), key)).toBeTruthy();
    await expect(composer(page)).toHaveValue('');
    await page.keyboard.type('Et la suite.');
    await page.getByRole('button', { name: 'Vérifier l’envoi' }).click();
    await page.getByRole('button', { name: 'Oublier le suivi local' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Oublier le suivi' }).click();
    await expect(composer(page)).toHaveValue('Brouillon protégé en cas de reçu discordant\n\nEt la suite.');
    await expect(composer(page), 'the next letter is for the message').toBeFocused();
    await expect(about(page)).toBeVisible();
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(1);
    expect(rig.chat.state.dispatches).toBe(1);
  },
);

test(
  'S0b · mismatched recovery receipt preserves pending state and newer draft without automatic retry while keeping history and decisions readable',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        b.desktop.chiefActions = false;
        b.desktop.messageCapability = unverifiedMessageCapability;
      },
      true,
      true,
      { eligible: false },
    );
    const op = 'op-mismatch-recovery';
    const original = rig.chat.handle;
    let missing = true;
    rig.chat.handle = (query) =>
      missing && query.operation ? { version: 1, turn: null } : original(query);
    const expectedIdentity = {
      id: 'sol',
      provider: 'codex',
      model: 'gpt-6.2-sol',
      fingerprint: syntheticFingerprint('expected-sol'),
    };
    const wrongIdentity = {
      id: 'sol',
      provider: 'codex',
      model: 'gpt-6.2-sol',
      fingerprint: syntheticFingerprint('different-sol'),
    };
    rig.chat.turns.push({
      seq: 1,
      operation: op,
      conversation: 'global',
      previous: 0,
      message: 'Message original',
      recipient: 'chief-of-staff',
      sent: Date.parse('2026-12-14T11:30:00Z'),
      state: 'answered',
      reply: 'Réponse historique visible malgré désaccord.',
      finished: Date.parse('2026-12-14T11:30:04Z'),
      profileIdentity: wrongIdentity,
    });
    const key = `fleet:dialogue:local:${rig.state.epoch}:global`;
    const pendingPayload = JSON.stringify({
      epoch: rig.state.epoch,
      conversation: 'global',
      operation: op,
      previous: 0,
      message: 'Message original',
      profile: expectedIdentity.id,
      fingerprint: expectedIdentity.fingerprint,
      profileIdentity: expectedIdentity,
      draft: 'Message original',
    });
    await page.evaluate(
      ([k, pending]) => {
        localStorage.setItem(k + ':pending', pending);
        localStorage.setItem(k + ':draft', 'Nouveau brouillon');
      },
      [key, pendingPayload],
    );
    await page.reload();

    await expect(page.getByText('Envoi à vérifier')).toBeVisible();
    const resumeDraft = page.getByRole('button', { name: 'Reprendre le brouillon' });
    await expect(resumeDraft).toBeEnabled();
    missing = false;
    await page.getByRole('button', { name: 'Vérifier l’envoi' }).click();
    await expect(page.getByRole('alert').first()).toContainText(/reçu ne correspond pas/i);
    await expect(resumeDraft).toBeDisabled({ timeout: 1500 });
    // History and decisions remain readable; pending and newer draft survive untouched; zero retries.
    await expect(page.getByText('Réponse historique visible malgré désaccord.')).toBeVisible();
    await expect(askCard(page)).toBeVisible();
    await expect(composer(page)).toHaveValue('Nouveau brouillon');
    expect(await page.evaluate((k) => localStorage.getItem(k + ':pending'), key)).toBe(pendingPayload);
    expect(rig.chat.state.dispatches).toBe(0);
    await page.getByRole('button', { name: 'Oublier le suivi local' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Oublier le suivi' }).click();
    await expect(composer(page)).toBeEditable();
    await expect(composer(page)).toHaveValue('Nouveau brouillon');
    await expect(page.getByText('Réponse historique visible malgré désaccord.')).toBeVisible();
    expect(await page.evaluate((k) => localStorage.getItem(k + ':pending'), key)).toBeNull();
    expect(rig.chat.state.dispatches).toBe(0);
  },
);

test('A corrupt pending receipt needs explicit confirmation and cannot erase a newer one @flow', async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const key = `fleet:dialogue:local:${rig.state.epoch}:global`;
  await page.evaluate((k) => {
    localStorage.setItem(k + ':pending', '{invalid');
    localStorage.setItem(k + ':draft', 'Brouillon à préserver');
  }, key);
  await page.reload();
  const forget = page.getByRole('button', { name: 'Oublier le suivi local' });
  const dialog = page.getByRole('alertdialog');
  const confirm = dialog.getByRole('button', { name: 'Oublier le suivi' });
  await expect(composer(page)).not.toBeEditable();
  await forget.click();
  await expect(dialog).toContainText('déjà été envoyé');
  await dialog.getByRole('button', { name: 'Annuler' }).click();
  expect(await page.evaluate((k) => localStorage.getItem(k + ':pending'), key)).toBe('{invalid');
  await forget.click();
  await page.evaluate((k) => localStorage.setItem(k + ':pending', '{other'), key);
  await confirm.click();
  expect(await page.evaluate((k) => localStorage.getItem(k + ':pending'), key)).toBe('{other');
  await expect(composer(page)).not.toBeEditable();
  await page.reload();
  await forget.click();
  await confirm.click();
  await expect(composer(page)).toBeEditable();
  await page.reload();
  await expect(composer(page)).toHaveValue('Brouillon à préserver');
  await expect(composer(page)).toBeEditable();
  await expect(forget).toHaveCount(0);
  expect(rig.chat.state.dispatches).toBe(0);
});

test(
  'S0b · legacy unbound recovery after lost ack handles v92 null-identity receipt safely and preserves newer substring draft while paused',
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
      profileIdentity: null,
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
  'S0b · bound v2 receipt recovery after lost ack and profile removal clears exact original draft, reference and attachments without persisting file contents',
  { tag: '@flow' },
  async ({ page }) => {
    const eligibleDefault = syntheticProfileOption({
      id: '@default',
      provider: 'claude',
      model: 'claude-sonnet-5-5',
      default: true,
      available: true,
    });
    const unverifiedDefault = syntheticProfileOption({
      id: '@default',
      provider: 'claude',
      model: 'claude-sonnet-5-5',
      default: true,
      available: false,
    });
    let capabilityMode: 'eligible' | 'unverified' = 'eligible';
    const rig = await open(
      page,
      (b) => {
        personal(b);
        b.needsYou.questions.items = [];
        b.desktop.chiefActions = capabilityMode === 'eligible';
        b.desktop.messageCapability =
          capabilityMode === 'eligible'
            ? eligibleDefault.messageCapability!
            : unverifiedDefault.messageCapability!;
      },
      true,
      true,
    );
    rig.chat.state.available = true;
    rig.chat.state.messageCapability = eligibleDefault.messageCapability!;
    rig.chat.state.profiles = [eligibleDefault];
    await page.reload();

    // Attach a PR reference from Mes PR.
    await visit(page, 'Mes PR');
    await page.getByRole('button', { name: /Affiner les droits/ }).click();
    await page.getByRole('button', { name: 'En parler à Fleet' }).click();
    await expect(about(page)).toContainText('À propos de la PR #42');

    // Stage an image attachment and type a quoted draft.
    await page.locator('input[type=file]').setInputFiles([
      { name: 'screen.png', mimeType: 'image/png', buffer: Buffer.from(tinyPngBase64, 'base64') },
    ]);
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(1);
    const draftText = '> Extrait cité\n\nClasse le dossier';
    await composer(page).fill(draftText);

    // Simulate lost acknowledgement after server commits the bound v2 turn.
    rig.chat.state.failAck = true;
    const lookup = rig.holdRequest('operation');
    await composer(page).press('Enter');
    await expect(page.getByText('Envoi à vérifier')).toBeVisible();

    const key = `fleet:dialogue:local:${rig.state.epoch}:global`;
    const storedPending = await page.evaluate((k) => localStorage.getItem(k + ':pending'), key);
    expect(storedPending).toBeTruthy();
    // File contents (base64) must NEVER be persisted in localStorage, while profileIdentity IS bound.
    expect(storedPending).not.toContain(tinyPngBase64);
    const parsedPending = JSON.parse(storedPending!);
    expect(parsedPending.profile).toBe('@default');
    expect(parsedPending.fingerprint).toBe(eligibleDefault.messageCapability!.profileIdentity!.fingerprint);
    expect(parsedPending.profileIdentity).toEqual(eligibleDefault.messageCapability!.profileIdentity);

    // Even if capability now becomes unavailable and the original profile changes/disappears, read-only recovery succeeds!
    capabilityMode = 'unverified';
    rig.chat.state.available = false;
    rig.chat.state.messageCapability = unverifiedDefault.messageCapability!;
    rig.chat.state.profiles = [unverifiedDefault];
    rig.chat.state.failAck = false;
    await expect.poll(lookup.waiting).toBe(true);
    lookup.release('timeout');
    await expect(page.getByText(/Lecture à vérifier/)).toBeVisible();
    await page.getByRole('button', { name: 'Vérifier l’envoi' }).click();
    await expect(page.getByText('Envoi à vérifier')).toHaveCount(0);
    await expect(composer(page)).toHaveValue('');
    await expect(about(page)).toHaveCount(0);
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(0);
    await expect(stopped(page)).toBeVisible();
    expect(rig.chat.state.dispatches).toBe(1);
  },
);

for (const [name, says] of [['Recharger', 'Lecture…'], ['Vérifier l’envoi', 'Vérification…']] as const)
  test(`What is asked again about a message on its way waits for the whole answer: ${name}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    rig.chat.state.failAck = true;
    const first = rig.holdRequest('operation');
    await composer(page).fill('Classe le dossier');
    await composer(page).press('Enter');
    await expect.poll(first.waiting).toBe(true);
    first.release('timeout');
    rig.chat.state.failAck = false;
    await expect(page.getByText(/Lecture à vérifier/)).toBeVisible();
    const held = rig.holdRequest('operation');
    await page.getByRole('button', { name, exact: true }).press('Enter');
    await expect.poll(held.waiting).toBe(true);
    const waits = page.locator('button[data-waiting]');
    await expect(waits).toHaveAccessibleName(says);
    await expect(waits).toBeFocused();
    await page.keyboard.press('Enter');
    expect(held.calls()).toBe(1);
    held.pass();
    await expect(page.getByText('Envoi à vérifier')).toHaveCount(0);
    await expect(waits).toHaveCount(0);
  });

test('keyboard navigation keeps long v2 profile lists inside a short 900x420 window with single scrollbar', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 420 });
  const profiles = Array.from({ length: 16 }, (_, i) =>
    syntheticProfileOption({
      id: i === 0 ? '@default' : i === 15 ? 'pi-last' : `profil-${i}`,
      provider: i === 15 ? 'pi' : i % 2 === 0 ? 'claude' : 'codex',
      model: i === 14 ? '' : i === 15 ? 'zai/glm-5.3' : `modèle-${i}`,
      default: i === 0,
      available: false,
      omitIdentity: i === 14,
    }),
  );
  const defaultCap = profiles[0].messageCapability!;
  const rig = await open(
    page,
    (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      board.desktop.chiefActions = false;
      board.desktop.messageCapability = defaultCap;
    },
    true,
    true,
    { eligible: false },
  );
  rig.chat.state.available = false;
  rig.chat.state.messageCapability = defaultCap;
  rig.chat.state.profiles = profiles;
  await page.reload();
  const picker = page.locator('[data-part=profile-picker] button').first();
  await picker.focus();
  await page.keyboard.press('Enter');
  const menu = page.getByRole('listbox', { name: 'Profils Fleet' });
  await expect(menu).toBeVisible();
  const nestedScrollers = await menu.evaluate(
    (el) =>
      [...el.querySelectorAll('*')].filter(
        (c) => ['auto', 'scroll'].includes(getComputedStyle(c).overflowY) && c.scrollHeight > c.clientHeight + 1,
      ).length,
  );
  expect(nestedScrollers).toBe(0);
  await profilesHoldFocus(page);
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

test(
  'S2.1 · four trust checks alone are counted on the day from every space, and stay on one line without false all-clear',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        b.needsYou.questions = { items: [], more: 0 };
        b.needsYou.trust = {
          items: [{ project: 'api' }, { project: 'web' }, { project: 'billing' }, { project: 'docs' }],
          more: 0,
        };
        b.desktop.hidden = 25;
      },
      true,
      true,
      { eligible: false },
    );

    /** With the five others of the board, an agent and four pull requests. */
    const waiting = () => expect(today(page)).toHaveAccessibleName('Aujourd’hui 9 pour toi');

    await waiting();
    await expect(headline(page)).toHaveText(/Quatre vérifications t’attendent\.$/);
    await expect(request(page)).toHaveCount(0);
    await expect(seeChecks(page)).toHaveText('Voir lesquelles');
    await openCheck(page, 'api');
    expect(await attention(page)).toEqual(['pastille']);
    expect(await tinted(page)).toEqual([]);

    const check = request(page);
    const from = check.locator('[data-part=request-from]');
    await expect(from).toHaveText('api, à vérifier :');
    await expect(check.getByRole('heading')).toHaveText('Claude Code ne fait pas encore confiance à ce dépôt.');
    await expect(check.locator('p').nth(1)).toHaveText(
      'Lance claude une fois dans ce dépôt et accepte. S’il ne sert plus, retire-le de son projet Fleet. Le détail est dans fleet control, sur ce poste.',
    );
    // Summary-only: no invented link, approval button, or interpolated command.
    await expect(check.locator('a')).toHaveCount(0);
    await expect(check.getByRole('button')).toHaveText(['Fermer', 'M’en parler', 'web', 'billing', 'docs']);
    await expect(check).not.toContainText('fleet control api');
    await expect(check).not.toContainText('fleet topo api');

    await check.getByRole('button', { name: 'docs' }).click();
    await expect(from).toHaveText('docs, à vérifier :');
    await expect(headline(page)).toBeFocused();
    await expect(check.getByRole('button')).toHaveText(['Fermer', 'M’en parler', 'api', 'web', 'billing']);

    // From Mes PR and Reviews, the day still counts them, in ink.
    for (const key of ['p', '3'] as const) {
      await page.getByRole('main').focus();
      await page.keyboard.press(key);
      await waiting();
      expect(await attention(page)).toEqual([]);
    }

    // Returning to Fleet dispatches zero model turns.
    await page.getByRole('main').focus();
    await page.keyboard.press('1');
    await expect(here(page)).toHaveText(/^Fleet/);
    expect(rig.chat.state.dispatches).toBe(0);
  },
);

for (const [name, setup, heading, words, waiting] of [
  [
    'unknown alone',
    (b: Parameters<NonNullable<Parameters<typeof open>[1]>>[0]) => {
      b.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
    },
    'Envoi Slack incertain',
    'Slack, à vérifier :',
    6,
  ],
  [
    'proposal alone',
    (b: Parameters<NonNullable<Parameters<typeof open>[1]>>[0]) => {
      b.needsYou.proposals = { items: [{ agent: 'deploy', summary: 'Publier la release' }], more: 0 };
    },
    'Publier la release',
    'Deploy, à vérifier :',
    6,
  ],
  [
    'blocked alone',
    (b: Parameters<NonNullable<Parameters<typeof open>[1]>>[0]) => {
      b.needsYou.blocked = { items: [{ name: 'worker-paiement' }], more: 0 };
    },
    'Cet agent est bloqué.',
    'Worker paiement, à vérifier :',
    6,
  ],
  [
    'omitted need alone',
    (b: Parameters<NonNullable<Parameters<typeof open>[1]>>[0]) => {
      b.needsYou.trust.more = 3;
      b.needsYou.questions.more = 2;
    },
    null,
    'Cinq demandes ne sont pas dans ce relevé.',
    5,
  ],
] as const) {
  test(`S2.1 · ${name} is told on the day from every space and blocks false all-clear in read-only mode`, { tag: '@flow' }, async ({ page }) => {
    await open(
      page,
      (b) => {
        b.needsYou.questions = { items: [], more: 0 };
        b.needsYou.unknown = { items: [], more: 0 };
        b.needsYou.proposals = { items: [], more: 0 };
        b.needsYou.blocked = { items: [], more: 0 };
        b.needsYou.trust = { items: [], more: 0 };
        setup(b);
      },
      false,
      false,
    );

    const opening = page.locator('[data-part=opening]');
    await expect(headline(page)).toHaveText(heading ? /Une vérification t’attend\.$/ : /Rien ne t’attend dans ce relevé\.$/);
    if (heading) await openCheck(page);
    await expect(opening).toContainText(words);
    if (heading) await expect(request(page).getByRole('heading')).toHaveText(heading);
    else await expect(request(page)).toHaveCount(0);
    await expect(opening).toContainText(heading ? 'Le détail est dans fleet control, sur ce poste.' : /fleet control ou fleet topo/);
    expect(await filled(page)).toEqual([]);

    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    await expect(today(page)).toHaveAccessibleName(`Aujourd’hui ${waiting} pour toi`);
    await expect(today(page)).toHaveAccessibleDescription(heading ? 'Touche 0' : `Touche 0 ${words}`);
  });
}

test(
  'S2.1 · hidden subjects and watches wait for nobody, and a stale or partial read is no false all-clear',
  { tag: '@flow' },
  async ({ page }) => {
    let mode: 'clean' | 'watches' | 'stale' | 'partial-pr' = 'clean';
    const { refresh } = await open(
      page,
      (b) => {
        personal(b);
        b.needsYou.questions = { items: [], more: 0 };
        b.desktop.hidden = 25;
        b.desktop.watch = [
          { repo: 'atelier/portail', number: 42, sha: null, seenSha: null, seenAt: null, updatedAt: null, state: 'active' },
        ];
        if (mode === 'watches') b.desktop.watchMore = 3;
        if (mode === 'stale') b.sources[0].stale = true;
        if (mode === 'partial-pr') {
          b.prs!.read = 2;
          b.prs!.total = 3;
        }
      },
      false,
      false,
    );

    await expect(request(page)).toHaveCount(0);
    await expect(headline(page)).toHaveText(/Rien ne t’attend\.$/);
    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    /** An agent and four pull requests. */
    const waiting = () => expect(today(page)).toHaveAccessibleName('Aujourd’hui 5 pour toi');
    await waiting();

    for (const doubt of ['stale', 'partial-pr', 'watches'] as const) {
      mode = doubt;
      await refresh();
      await waiting();
      await page.getByRole('main').focus();
      await page.keyboard.press('1');
      await expect(headline(page), doubt).toHaveText(/Rien ne t’attend dans ce relevé\.$/);
      await expect(request(page)).toHaveCount(0);
      mode = 'clean';
      await refresh();
      await expect(headline(page)).toHaveText(/Rien ne t’attend\.$/);
      await page.getByRole('main').focus();
      await page.keyboard.press('p');
    }
  },
);

test(
  'S2.1 · mixed needs ask one decision first, then the others, then the checks, with homonyms and deduplicated IDs',
  { tag: '@flow' },
  async ({ page }) => {
    await open(
      page,
      (b) => {
        const first = b.needsYou.questions.items[0];
        const second = b.needsYou.questions.items[1];
        // Duplicate reliable ID must collapse to one; homonyms without ID must stay distinct.
        b.needsYou.questions = { items: [first, { ...first }, second], more: 2 };
        b.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi incertain' }], more: 0 };
        b.needsYou.blocked = { items: [{ name: 'worker' }, { name: 'worker' }], more: 0 };
        b.needsYou.trust = { items: [{ project: 'api' }, { project: 'api' }], more: 1 };
      },
      true,
      true,
      { eligible: false },
    );

    await expect(askCard(page)).toBeVisible();
    await expect(headline(page)).toHaveText(/Deux décisions et cinq vérifications t’attendent\.$/);
    await expect(page.locator('[data-part=opening]')).toContainText('Trois demandes ne sont pas dans ce relevé.');
    expect(await filled(page)).toEqual([]);
    expect(await tinted(page)).toEqual([]);

    await expect(request(page)).toContainText('Ensuite : Navigation, Slack et quatre autres.');
    await request(page).getByRole('button', { name: 'quatre autres' }).click();
    const rest = page.getByRole('complementary', { name: 'Ce qui t’attend' }).getByRole('listitem');
    await expect(rest).toHaveCount(7);
    await expect(rest.nth(1)).toContainText('Navigation');
    await expect(rest.nth(2)).toHaveText('Slack envoi incertain');
    await expect(rest.filter({ hasText: 'worker' })).toHaveCount(2);
    await expect(rest.filter({ hasText: 'api' })).toHaveCount(2);

    // The day counts both decisions and verifications.
    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    await expect(today(page)).toHaveAccessibleName('Aujourd’hui 12 pour toi');
  },
);

test(
  'S2.1 · refresh during an active decision and composer draft keeps selection, drafts and scroll intact',
  { tag: '@flow' },
  async ({ page }) => {
    let arrived = false;
    let tick = 0;
    const rig = await open(
      page,
      (b) => {
        b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
        const base = b.needsYou.questions.items.slice(0, 2);
        if (arrived) {
          b.needsYou.questions = {
            items: [
              {
                id: 'q-urgent',
                priority: 0,
                actionable: false,
                asker: 'API',
                project: 'API',
                createdAt: '2026-12-12T07:00:00Z',
                text: 'Urgence nouvellement arrivée',
              },
              ...base,
            ],
            more: 1,
          };
          b.needsYou.trust = {
            items: [{ project: 'api' }, { project: 'web' }, { project: 'billing' }, { project: 'docs' }],
            more: 0,
          };
        } else {
          b.needsYou.questions = { items: base, more: 0 };
        }
      },
      true,
      true,
      { eligible: false },
    );

    // Start drafting on the active decision and in the Chief composer.
    const card = askCard(page);
    await expect(card).toBeVisible();
    await card.getByRole('radio', { name: /Griser/ }).check();
    await card.getByRole('button', { name: 'Ajouter une précision' }).click();
    await card.getByRole('textbox').fill('Brouillon décision en cours');
    await composer(page).fill('Brouillon message Chief');

    // Refresh injects a higher-priority question and 4 trust checks + 1 omitted.
    arrived = true;
    await rig.refresh();

    await expect(card.getByRole('radio', { name: /Griser/ })).toBeChecked();
    await expect(card.getByRole('textbox')).toHaveValue('Brouillon décision en cours');
    await expect(headline(page)).toHaveText(/Trois décisions et quatre vérifications t’attendent\.$/);
    await expect(card).toContainText('Ensuite : API, Navigation et quatre autres.');
    await expect(composer(page)).toHaveValue('Brouillon message Chief');
    expect(rig.chat.state.dispatches).toBe(0);
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);

for (const colorScheme of ['light', 'dark'] as const) {
  test(
    `S2.1 · the list of what waits meets contrast and focus invariants and keeps its place, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      await page.setViewportSize({ width: 900, height: 520 });
      await open(
        page,
        (b) => {
          b.needsYou.questions = { items: [], more: 0 };
          b.needsYou.trust = {
            items: Array.from({ length: 14 }, (_, i) => ({ project: `projet-${i + 1}` })),
            more: 2,
          };
        },
        true,
        true,
        { eligible: false },
      );

      const check = request(page);
      await expect(seeChecks(page)).toBeVisible();
      expect(await faint(page, 'texts')).toEqual([]);
      await openCheck(page);
      expect(await faint(page, 'texts')).toEqual([]);
      expect(await faint(page, 'outlines')).toEqual([]);

      const others = check.getByRole('button', { name: 'onze autres' });
      await page.keyboard.press('Shift');
      await others.focus();
      expect(await focusMark(page, others)).toMatchObject({ ring: { width: 2 }, asked: { width: 2, ink: true } });

      await others.press('Enter');
      const rest = page.getByRole('complementary', { name: 'Ce qui t’attend' });
      await expect(rest.getByRole('listitem')).toHaveCount(14);
      expect(await faint(page, 'texts')).toEqual([]);
      const rows = rest.locator('.scroller');
      await scrolls(rows, 90);
      const beforeScroll = await rows.evaluate((el) => el.scrollTop);
      expect(beforeScroll).toBeGreaterThan(50);

      await page.keyboard.press('p');
      await expect(today(page)).toHaveAccessibleName('Aujourd’hui 19 pour toi');
      await page.keyboard.press('1');
      await expect(rest).toBeVisible();
      const afterScroll = await rows.evaluate((el) => el.scrollTop);
      expect(Math.abs(afterScroll - beforeScroll)).toBeLessThanOrEqual(2);
      await page.keyboard.press('Escape');
      await expect(others).toBeFocused();

      // Switching source to macbook-work names the remote host in the verified CLI recourse.
      await choose(page, 'macbook-work');
      await visit(page, 'Fleet');
      await openCheck(page);
      await expect(check).toContainText('Le détail est dans fleet control, sur macbook-work.');
    },
  );
}

for (const removed of [false, true]) {
  test(`T1 continuity · ${removed ? 'a missing decision keeps the typed answer' : 'reading a decision survives an urgent arrival'}`, { tag: '@flow' }, async ({ page }) => {
    let changed = false;
    const rig = await open(page, b => {
      const [a, bNext] = b.needsYou.questions.items;
      b.needsYou.questions.items = changed
        ? [{ ...bNext, priority: 0, createdAt: '2020-01-01T00:00:00Z' }, ...(removed ? [] : [a])]
        : [a];
    }, true, true);
    const card = askCard(page);
    const option = card.getByRole('radio', { name: /Griser/ });
    await expect(option).toBeVisible();
    if (removed) {
      await option.check();
      await card.getByRole('button', { name: 'Ajouter une précision' }).click();
      await card.getByRole('textbox').fill('Ne pas supprimer le raccourci');
    }
    changed = true;
    await rig.refresh();
    if (removed) {
      await expect(card).toContainText('Cette question n’attend plus ta réponse');
      await expect(card).toContainText('Ne pas supprimer le raccourci');
      await expect(card.getByRole('button', { name: /Envoyer|Continuer/ })).toHaveCount(0);
      await awake(page);
      await card.getByRole('button', { name: 'Suivant : Navigation' }).click();
      await expect(page.locator('[data-target="question:q1"]')).toBeVisible();
      expect(await page.evaluate(() => JSON.stringify(localStorage))).toContain('Ne pas supprimer le raccourci');
    } else {
      await expect(option).toBeVisible();
      await expect(option).not.toBeChecked();
      await expect(headline(page)).toHaveText(/Deux décisions t’attendent\.$/);
      await expect(card).toContainText('Ensuite : Navigation.');
    }
    expect(rig.chat.decisions.calls).toEqual([]);
  });
}

for (const writing of ['decision', 'conversation']) {
  for (const compact of [false, true]) {
    test(`Polling removes a decision while writing in the ${writing}, compact=${compact} @flow`, async ({ page }) => {
      if (compact) await page.setViewportSize({ width: 900, height: 650 });
      await page.clock.install();
      let gone = false;
      const rig = await open(page, b => {
        b.needsYou.questions.items = [b.needsYou.questions.items[gone ? 1 : 0]];
      }, true, true, { eligible: !compact });
      const card = askCard(page);
      await card.getByRole('radio', { name: /Griser/ }).check();
      await card.getByRole('button', { name: 'Ajouter une précision' }).click();
      await card.getByRole('textbox').fill('Préserver les raccourcis');
      if (writing === 'conversation') await composer(page).fill('À relire');
      gone = true;
      await page.clock.fastForward(5100);
      await expect(card).toContainText('Cette question n’attend plus ta réponse');
      const focused = writing === 'decision' ? headline(page) : composer(page);
      await expect(focused).toBeFocused();
      await expect(focused).toBeInViewport({ ratio: 1 });
      await expect(card.getByText(/Préserver les raccourcis/)).toHaveCSS('font-weight', '560');
      await expect(card.getByText('Sans réponse').first()).toHaveCSS('font-weight', '400');
      await expect(card).toContainText('Suivant : Navigation');
      gone = false;
      await page.clock.fastForward(5100);
      await expect(card.getByRole('textbox')).toHaveValue('Préserver les raccourcis');
      await expect(focused).toBeFocused();
      expect(rig.chat.decisions.calls).toEqual([]);
    });
  }
}

for (const other of [false, true]) {
  test(`D1 · a read-only decision excludes itself from remaining requests, other=${other} @flow`, async ({ page }) => {
    let readOnly = false;
    const rig = await open(page, b => {
      const [first, second] = b.needsYou.questions.items;
      b.needsYou.questions.items = [{ ...first, actionable: !readOnly }, ...(other ? [second] : [])];
    }, true, true);
    const card = askCard(page);
    await card.getByRole('radio', { name: /Griser/ }).check();
    readOnly = true;
    await rig.refresh();
    await expect(card).toContainText('Tu ne peux plus y répondre d’ici');
    await expect(card).toContainText('Griser le bouton Exporter');
    await expect(card).not.toContainText('absente');
    if (other) await expect(card).toContainText('Suivant : Navigation');
    else await expect(card).not.toContainText(/Ensuite|Suivant/);
    await awake(page);
    await card.getByRole('button', { name: other ? 'Suivant : Navigation' : 'Fermer' }).click();
    await expect(page.locator(other ? '[data-target="question:q1"]' : '[data-target="question:group"]')).toBeVisible();
    await expect(page.getByText('Envoi suspendu', { exact: false })).toHaveCount(0);
    expect(rig.chat.decisions.calls).toEqual([]);
  });
}

test('D1 · a late conversation cannot take slash focus from a decision draft @flow', async ({ page }) => {
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const rig = await open(page, undefined, true, true, {
    read: false,
    prepare(chat) {
      const original = chat.handle;
      chat.handle = ((q: Parameters<typeof original>[0]) =>
        q.conversation ? gate.then(() => original(q)) : original(q)) as typeof original;
    },
  });
  const card = askCard(page);
  await expect(card.getByRole('radio', { name: /Griser/ })).toBeVisible();
  await page.keyboard.press('/');
  await card.getByRole('radio', { name: /Griser/ }).check();
  await card.getByRole('button', { name: 'Ajouter une précision' }).click();
  const field = card.getByRole('textbox');
  await field.fill('Répondre ici');
  release();
  await expect(composer(page)).toBeVisible();
  await expect(field).toBeFocused();
  await page.keyboard.type(' encore');
  await expect(field).toHaveValue('Répondre ici encore');
  await expect(composer(page)).toHaveValue('');
  expect(rig.chat.decisions.calls).toEqual([]);
});

test('A wheel gesture cancels pending slash navigation while the conversation loads @flow', async ({ page }) => {
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  await open(page, undefined, true, true, {
    read: false,
    prepare(chat) {
      const original = chat.handle;
      chat.handle = ((q: Parameters<typeof original>[0]) =>
        q.conversation ? gate.then(() => original(q)) : original(q)) as typeof original;
    },
  });
  await expect(askCard(page).getByRole('radio', { name: /Griser/ })).toBeVisible();
  await page.keyboard.press('/');
  await page.getByRole('main').dispatchEvent('wheel', { deltaY: 200 });
  release();
  await expect(composer(page)).toBeVisible();
  await expect(composer(page)).not.toBeFocused();
});

for (const [width, height] of [[900, 650], [1280, 800], [1440, 900], [1680, 910]]) {
  test(`A decision that leaves with the focus preserves the discussion at ${width}px @flow`, async ({ page }) => {
    const wide = width >= 1200;
    await page.setViewportSize({ width, height });
    await page.clock.install();
    let gone = false;
    await open(page, b => {
      b.needsYou.questions.items = [b.needsYou.questions.items[gone ? 1 : 0]];
    }, true, true, { eligible: false, prepare: chat => seedMessages(chat, 9) });
    const card = askCard(page);
    await card.getByRole('radio', { name: /Griser/ }).check();
    await card.getByRole('button', { name: 'Ajouter une précision' }).click();
    await card.getByRole('textbox').fill('Préserver les raccourcis');
    await afterWorkspaceResize(page);
    const read = page.locator('[data-part=message]').nth(wide ? 6 : 2);
    await read.evaluate(el => el.scrollIntoView({ block: 'start' }));
    await page.clock.runFor(200);
    if (wide) await expect(card).toBeInViewport({ ratio: 1 });
    else await expect(card).not.toBeInViewport();
    await expect(card.getByRole('textbox')).toBeFocused();
    await expect(read).toBeInViewport();
    const top = () => read.evaluate(el => el.getBoundingClientRect().top);
    const position = await top();
    for (const removed of [true, false]) {
      gone = removed;
      await page.clock.fastForward(5100);
      if (removed) await expect(card).toContainText('Cette question n’attend plus ta réponse');
      else await expect(card.getByRole('textbox')).toHaveValue('Préserver les raccourcis');
      await page.clock.runFor(250);
      await expect(headline(page)).toBeFocused();
      await afterWorkspaceResize(page);
      expect(Math.abs((await top()) - position)).toBeLessThanOrEqual(1);
    }
  });
}

test('A disconnected poll keeps the last board without shifting the transcript twice @flow', async ({ page }) => {
  await page.clock.install();
  const rig = await open(page, undefined, true, true, { eligible: false, prepare: chat => seedMessages(chat, 9) });
  const card = askCard(page);
  await card.getByRole('radio', { name: /Griser/ }).check();
  await card.getByRole('button', { name: 'Ajouter une précision' }).click();
  await card.getByRole('textbox').fill('Préserver les raccourcis');
  await page.getByRole('main').evaluate(el => { el.scrollTop = el.scrollHeight - el.clientHeight - 155; });
  await page.clock.runFor(200);
  const top = () => page.locator('[data-part=message]').nth(7).evaluate(el => el.getBoundingClientRect().top);
  const position = await top();
  for (const offline of [true, false]) {
    rig.state.offline = offline;
    await page.clock.fastForward(offline ? 5100 : 10500);
    // Once Fleet answers again, the line goes back to the profile, which cannot send.
    await expect(stopped(page)).toContainText(offline ? 'Hors connexion depuis' : /isolation/i);
    await page.clock.runFor(250);
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await expect(card.getByRole('textbox')).toHaveValue('Préserver les raccourcis');
    expect(Math.abs((await top()) - position)).toBeLessThanOrEqual(1);
  }
});

for (const [gap, changed] of [[155, true], [0, false], [0, true]] as const) {
  for (const recover of [false, true]) {
    test(`A decision detail retry keeps the visible message in place, gap=${gap}, changed=${changed}, recover=${recover} @flow`, async ({ page }) => {
      await page.clock.install();
      const rig = await open(page, board => {
        board.needsYou.questions.items = board.needsYou.questions.items.slice(0, 1);
      }, true, true, {
        eligible: false,
        prepare(chat) {
          seedMessages(chat, 9);
          const handle = chat.handle;
          chat.handle = request => request.decision ? 'timeout' : handle(request);
        },
      });
      const card = askCard(page);
      const warning = card.locator('[data-tone=warning]').filter({ hasText: 'Lecture impossible' });
      await expect(warning).toBeVisible();
      const message = page.locator('[data-part=message]').nth(gap ? 7 : 8);
      await expect(message).toBeAttached();
      await readAt(page, gap);
      await expect(card).toBeInViewport({ ratio: 1 });
      await expect(message).toBeInViewport();
      const top = () => message.evaluate(el => el.getBoundingClientRect().top);
      const initial = await top();
      const drift = async () => {
        await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
        return Math.abs(await top() - initial);
      };

      // The board is healthy. Only the private detail failed and is being retried.
      const retry = rig.holdRequest('decision');
      if (changed) rig.state.latest++;
      await page.clock.fastForward(5100);
      await expect.poll(retry.waiting).toBe(true);
      await expect(warning, 'it is true until Fleet answers').toBeVisible();
      expect.soft(await drift()).toBeLessThanOrEqual(1);
      retry.release(recover ? rig.chat.decisions.handle({ decision: { epoch: rig.state.epoch, id: 'group' } }) : 'timeout');
      await expect(recover ? card.getByRole('radio', { name: /Griser/ }) : warning).toBeVisible();
      expect(await drift()).toBeLessThanOrEqual(1);
      expect(rig.chat.decisions.calls).toEqual([]);
    });
  }
}

for (const gap of [0, 155]) {
  test(`A decision detail failing again at once never moves the visible message, gap=${gap} @flow`, async ({ page }) => {
    await page.clock.install();
    // React schedules on setImmediate when there is one. As a microtask, it leaves no room
    // for a frame between the error leaving and coming back.
    await page.addInitScript(() => {
      Object.assign(window, { setImmediate: (run: () => void) => queueMicrotask(run) });
    });
    const rig = await open(page, board => {
      board.needsYou.questions.items = board.needsYou.questions.items.slice(0, 1);
    }, true, true, {
      eligible: false,
      prepare(chat) {
        seedMessages(chat, 9);
        const handle = chat.handle;
        chat.handle = request => request.decision ? 'timeout' : handle(request);
      },
    });
    const card = askCard(page);
    const warning = card.locator('[data-tone=warning]').filter({ hasText: 'Lecture impossible' });
    await expect(warning).toBeVisible();
    const message = page.locator('[data-part=message]').nth(7);
    await expect(message).toBeAttached();
    await readAt(page, gap);
    // Refuse inside the page: a reply from the test process usually takes a frame or more.
    const retries = await page.evaluateHandle(() => {
      const bridge = (window as Window & typeof globalThis & {
        __TAURI_INTERNALS__: { invoke(name: string, args: { request?: { decision?: unknown } }): Promise<unknown> };
      }).__TAURI_INTERNALS__;
      const invoke = bridge.invoke;
      const retries = { count: 0 };
      bridge.invoke = async (name, args) => {
        if (!args.request?.decision) return invoke(name, args);
        retries.count++;
        throw 'timeout';
      };
      return retries;
    });
    const top = () => message.evaluate(el => el.getBoundingClientRect().top);
    const initial = await top();
    rig.state.latest++;
    await page.clock.fastForward(5100);
    await expect.poll(() => retries.evaluate(r => r.count)).toBeGreaterThan(0);
    await expect(warning).toBeVisible();
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    expect(Math.abs(await top() - initial)).toBeLessThanOrEqual(1);
  });
}

for (const [gap, shrink] of [[155, false], [155, true], [0, true]] as const) {
  test(`A decision resize still pending when the board arrives is applied once, gap=${gap}, shrink=${shrink} @flow`, async ({ page }) => {
    await page.clock.install();
    const rig = await open(page, undefined, true, true, { prepare: chat => seedMessages(chat, 9) });
    await expect(askCard(page).getByRole('radio').first()).toBeVisible();
    const message = page.locator('[data-part=message]').nth(7);
    await expect(message).toBeAttached();
    const priority = page.locator('[data-part=priority]');
    if (shrink) {
      // The mock clock advances timers, but not the browser's ResizeObserver.
      // Establish the expanded layout before measuring the subsequent shrink.
      await priority.evaluate(el => new Promise<void>(resolve => {
        el.style.paddingBottom = '44px';
        const observer = new ResizeObserver(() => {
          observer.disconnect();
          resolve();
        });
        observer.observe(el);
      }));
      await page.clock.runFor(200);
    }
    await readAt(page, gap);
    const top = () => message.evaluate(el => el.getBoundingClientRect().top);
    const initial = await top();
    // Model a private detail resizing just before snapshot delivery in the same frame.
    const padding = shrink ? '0px' : '293px';
    await page.evaluate(padding => {
      const bridge = (window as Window & typeof globalThis & {
        __TAURI_INTERNALS__: { invoke(name: string, args: unknown): Promise<unknown> };
      }).__TAURI_INTERNALS__;
      const invoke = bridge.invoke;
      bridge.invoke = async (name, args) => {
        const response = await invoke(name, args);
        if (name === 'snapshot') document.querySelector<HTMLElement>('[data-part=priority]')!.style.paddingBottom = padding;
        return response;
      };
    }, padding);
    rig.state.latest++;
    await page.clock.fastForward(5100);
    await expect(priority).toHaveCSS('padding-bottom', padding);
    await page.clock.runFor(200);
    expect(Math.abs(await top() - initial)).toBeLessThanOrEqual(1);
  });
}

for (const gap of [0, 155]) {
  test(`A reply and a decision detail arriving in one frame respect a reading gap of ${gap}px @flow`, async ({ page }) => {
    await page.clock.install();
    const rig = await open(page, undefined, true, true, { prepare: chat => seedMessages(chat, 9) });
    await expect(askCard(page).getByRole('radio').first()).toBeVisible();
    const messages = page.locator('[data-part=message]');
    await expect(messages).toHaveCount(9);
    const main = page.getByRole('main');
    await readAt(page, gap);
    const position = await messages.nth(7).evaluate(el => el.getBoundingClientRect().top);
    // Expand the detail just before the new reply, before ResizeObserver can run.
    await page.evaluate(() => {
      const host = window as Window & typeof globalThis & {
        __TAURI_INTERNALS__: { invoke(name: string, args: { request?: { conversation?: unknown } }): Promise<unknown> };
      };
      const bridge = host.__TAURI_INTERNALS__;
      const invoke = bridge.invoke;
      bridge.invoke = async (name, args) => {
        const response = await invoke(name, args);
        if (name === 'exchange' && args.request?.conversation) {
          document.querySelector<HTMLElement>('[data-part=priority]')!.style.paddingBottom = '335px';
        }
        return response;
      };
    });
    seedMessages(rig.chat, 10);
    await page.clock.fastForward(5100);
    await expect(messages).toHaveCount(10);
    await expect(page.locator('[data-part=priority]')).toHaveCSS('padding-bottom', '335px');
    await page.clock.runFor(200);
    const drift = gap
      ? await messages.nth(7).evaluate(el => el.getBoundingClientRect().top) - position
      : await main.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight);
    expect(Math.abs(drift)).toBeLessThanOrEqual(1);
  });
}
