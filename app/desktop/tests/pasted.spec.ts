import { expect, test, type Locator, type Page } from '@playwright/test';
import { beside, day, every, morning } from './beside';
import { order } from './factory';
import { personal } from './personal';
import { pocket, small } from './phone';
import { caretAt, open, poll, seedMessages, visit } from './rig';

const now = Date.parse('2026-12-15T10:00:00Z');
const lines25 = Array.from({ length: 25 }, (_, i) => `Ligne ${i + 1} du journal`).join('\n');
const lines25b = Array.from({ length: 25 }, (_, i) => `Autre ${i + 1} du journal`).join('\n');
const chars1500 = 'a'.repeat(1500);
const short24 = Array.from({ length: 24 }, (_, i) => `Ligne ${i + 1}`).join('\n');
const short24Trailing = `${short24}\n`;

/** Dispatches a paste event with plain text (and optional file or Ctrl+Shift+V), falling back to insertText when not folded. */
async function pasteText(
  field: Locator,
  text: string,
  opts?: { name: string; mime: string } | { file?: { name: string; mime: string }; rawKey?: boolean },
) {
  const file = opts && 'name' in opts ? opts : opts?.file;
  const rawKey = opts && 'rawKey' in opts ? !!opts.rawKey : false;
  await field.focus();
  await field.evaluate(
    (el: HTMLTextAreaElement, { payload, file, rawKey }) => {
      if (rawKey) {
        el.dispatchEvent(new KeyboardEvent('keydown', { key: 'V', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
      }
      const dt = new DataTransfer();
      dt.setData('text/plain', payload);
      if (file) dt.items.add(new File(['img-bytes'], file.name, { type: file.mime }));
      const ev = new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: dt });
      if (!ev.clipboardData?.getData('text/plain')) Object.defineProperty(ev, 'clipboardData', { value: dt });
      if (el.dispatchEvent(ev)) document.execCommand('insertText', false, payload.replace(/\r\n?/g, '\n'));
    },
    { payload: text, file, rawKey },
  );
}

/** Dispatches a paste event carrying a file alone (such as an image screenshot). */
async function pasteFile(field: Locator, name = 'capture.png', mime = 'image/png') {
  await field.focus();
  await field.evaluate(
    (el: HTMLTextAreaElement, { name, mime }) => {
      const dt = new DataTransfer();
      dt.items.add(new File(['img-bytes'], name, { type: mime }));
      const ev = new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: dt });
      if (!ev.clipboardData?.files?.length) Object.defineProperty(ev, 'clipboardData', { value: dt });
      el.dispatchEvent(ev);
    },
    { name, mime },
  );
}

async function openNewWork(page: Page) {
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: (chat) =>
      Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        expects: true,
        orders: [order('export', 'building', now, { title: 'Exporter' })],
      }),
  });
  await visit(page, 'Usine');
  await page.getByRole('region', { name: 'Usine', exact: true }).getByRole('button', { name: 'Nouveau travail' }).click();
  const form = page.getByRole('form', { name: 'Nouveau travail' });
  await expect(form).toBeVisible();
  return { rig, form, field: form.getByLabel('Demande') };
}

async function openAgent(page: Page, agentName = 'Iris') {
  const rig = await day(page, morning());
  const list = await every(page);
  await list.getByRole('listitem').getByRole('button').filter({ hasText: agentName }).first().click();
  const box = beside(page).getByRole('textbox');
  const wake = beside(page).getByRole('button', { name: /^Écrire à l’agent/ });
  await box.or(wake).first().waitFor();
  if (!(await box.count())) await wake.click();
  await expect(box).toBeVisible();
  return { rig, box: beside(page).locator('.composer-box'), field: box };
}

test('attached folded paste lifecycle: thresholds, order, unfold at caret, remove, screen reader names and announcements', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');
  const live = page.locator('[data-part=composer] [data-part=pasted-live]');

  // Under threshold (24 lines, even with trailing newline): stays inline, no chip.
  await pasteText(field, short24Trailing);
  await expect(chips).toHaveCount(0);
  await expect(field).toHaveValue(short24Trailing);

  // At 25 lines (with Windows CRLF + trailing newline): folds over the words as "25 lignes".
  await field.fill('Regarde ce lgo');
  await pasteText(field, `${lines25}\n`.replace(/\n/g, '\r\n'));
  await expect(chips).toHaveCount(1);
  await expect(chips).toContainText('Texte collé');
  await expect(chips).toContainText('25 lignes');
  await expect(live).toContainText('25 lignes');

  // Fixing a typo in the words keeps words clean and chip attached after them.
  await page.keyboard.press('Backspace');
  await page.keyboard.press('Backspace');
  await page.keyboard.type('og');
  await expect(field).toHaveValue('Regarde ce log');

  // Two chips of the same length have distinct accessible names for a screen reader.
  await pasteText(field, lines25b);
  await expect(chips).toHaveCount(2);
  const names = await chips.locator('button').evaluateAll((els) => els.map((el) => el.getAttribute('aria-label')));
  expect(new Set(names).size).toBe(names.length);

  // Sending sends words, then chips in paste order separated by blank lines.
  await field.press('Enter');
  await expect(chips).toHaveCount(0);
  await expect(field).toHaveValue('');
  await expect.poll(() => rig.chat.turns.at(-1)?.message).toBe(`Regarde ce log\n\n${lines25}\n\n\n${lines25b}`);

  // Paste alone (empty words): no leading blank line.
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  await field.press('Enter');
  await expect.poll(() => rig.chat.turns.at(-1)?.message).toBe(lines25);

  // One press reads whole; "Remettre dans le message" puts it at the current caret and announces.
  await field.fill('Début  fin');
  await pasteText(field, lines25);
  await caretAt(field, 6);
  await chips.getByRole('button', { name: /Lire le texte collé/ }).click();
  const dialog = page.getByRole('dialog', { name: 'Texte collé' });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('pre')).toHaveText(lines25);
  await dialog.getByRole('button', { name: 'Remettre dans le message' }).click();
  await expect(dialog).toBeHidden();
  await expect(chips).toHaveCount(0);
  await expect(field).toHaveValue(`Début ${lines25} fin`);
  await expect(field).toBeFocused();
  await expect(live).toContainText(/remis/i);

  // Ctrl+A then Backspace clears words and leaves the chip intact.
  await field.fill('Quelques mots');
  await pasteText(field, chars1500);
  await expect(chips).toHaveCount(1);
  await field.press('ControlOrMeta+a');
  await field.press('Backspace');
  await expect(field).toHaveValue('');
  await expect(chips).toHaveCount(1);

  // Remove button takes chip away, keeps focus for typing, announces via UndoLine (role="status").
  await chips.getByRole('button', { name: /Retirer/ }).click();
  await expect(chips).toHaveCount(0);
  await expect(page.locator('[data-part=composer] [role=status]').filter({ hasText: 'Texte collé retiré' })).toBeVisible();
  await page.keyboard.type('suite');
  await expect(field).toHaveValue('suite');
  // UndoLine can restore the removed chip even after typing other words.
  await page.getByRole('button', { name: /^Annuler/ }).click();
  await expect(chips).toHaveCount(1);
  await expect(field).toHaveValue('suite');
});

test('H5 and last-act chip undo: typed words before a paste never vanish with one Ctrl+Z, and immediate Ctrl+Z reverses paste, remove, and unfold', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  // H5: type "avant", paste, type " apres" with NO caret move -> first Ctrl+Z undoes ONLY " apres".
  await field.focus();
  await page.keyboard.type('avant');
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  await page.keyboard.type(' apres');
  await expect(field).toHaveValue('avant apres');
  await page.keyboard.press('ControlOrMeta+z');
  await expect(field).toHaveValue('avant');
  await expect(chips).toHaveCount(1);
  await page.keyboard.press('ControlOrMeta+z');
  await expect(field).toHaveValue('');
  await expect(chips).toHaveCount(1);

  // Immediate Ctrl+Z after paste removes the chip (and restores a replaced selection).
  await field.fill('Avant milieu après');
  await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(6, 12));
  await pasteText(field, chars1500);
  await expect(chips).toHaveCount(2);
  await expect(field).toHaveValue('Avant  après');
  await page.keyboard.press('ControlOrMeta+z');
  await expect(chips).toHaveCount(1);
  await expect(field).toHaveValue('Avant milieu après');

  // Immediate Ctrl+Z after remove (x) restores the chip.
  await chips.getByRole('button', { name: /Retirer/ }).click();
  await expect(chips).toHaveCount(0);
  await page.keyboard.press('ControlOrMeta+z');
  await expect(chips).toHaveCount(1);

  // Immediate Ctrl+Z after "Remettre dans le message" removes the inserted text and restores the chip.
  await field.fill('Avant ');
  await caretAt(field, 6);
  await chips.getByRole('button', { name: /Lire le texte collé/ }).click();
  await page.getByRole('dialog', { name: 'Texte collé' }).getByRole('button', { name: 'Remettre dans le message' }).click();
  await expect(chips).toHaveCount(0);
  await expect(field).toHaveValue(`Avant ${lines25}`);
  await page.keyboard.press('ControlOrMeta+z');
  await expect(chips).toHaveCount(1);
  await expect(field).toHaveValue('Avant ');
});

test('a long paste inside an open code fence or via Ctrl+Shift+V is not folded', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  // Inside an open ``` block: pastes directly without folding.
  await field.fill('```ts\n');
  await caretAt(field, 6);
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(0);
  await expect(field).toHaveValue(`\`\`\`ts\n${lines25}`);

  // After closing the block: folds normally again.
  await field.fill('```ts\ncode\n```\n');
  await caretAt(field, 15);
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  await chips.getByRole('button', { name: /Retirer/ }).click();

  // Ctrl+Shift+V pastes unfolded even outside a code fence; the next regular paste folds again.
  await field.fill('Brut : ');
  await caretAt(field, 7);
  await pasteText(field, lines25, { rawKey: true });
  await expect(chips).toHaveCount(0);
  await expect(field).toHaveValue(`Brut : ${lines25}`);
  await pasteText(field, lines25b);
  await expect(chips).toHaveCount(1);
});

test('H1: with a proposal on top, own pastes never leak into it and the proposal owns its own chips', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  await field.fill('Mon journal');
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);

  // Open a proposal over the owner's draft ("En parler à Fleet" on a PR).
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk] button[data-pull]').first().click();
  await page.getByRole('button', { name: 'En parler à Fleet' }).first().click();
  await expect(box.locator('[data-part=about]')).toBeVisible();
  // Owner's chip is NOT shown in the proposal.
  await expect(chips).toHaveCount(0);

  // Proposal can have its own chip and remove it with x.
  await pasteText(field, lines25b);
  await expect(chips).toHaveCount(1);
  await chips.getByRole('button', { name: /Retirer/ }).click();
  await expect(chips).toHaveCount(0);

  // Sending the proposal does NOT include the owner's folded paste, which comes back afterward.
  await field.fill('Que faire ?');
  await field.press('Enter');
  await expect.poll(() => rig.chat.turns.at(-1)?.message).not.toContain('Ligne 25');
  await expect(field).toHaveValue('Mon journal');
  await expect(chips).toHaveCount(1);
});

test('H6: unfolding 3,000 lines inserts exact value including HTML entities and trailing newline', { tag: '@flow' }, async ({ page }) => {
  const { field, form } = await openNewWork(page);
  const big = Array.from({ length: 3000 }, (_, i) => `Ligne ${i + 1}: <a & b>\tval`).join('\n') + '\n';
  await field.fill('Début  fin');
  await pasteText(field, big);
  await caretAt(field, 6);
  await form.locator('[data-part=pasted-chip]').getByRole('button', { name: /Lire le texte collé/ }).click();
  await page.getByRole('dialog', { name: 'Texte collé' }).getByRole('button', { name: 'Remettre dans le message' }).click();
  await expect(form.locator('[data-part=pasted-chip]')).toHaveCount(0);
  await expect(field).toHaveValue(`Début ${big} fin`);
});

test('H7: a clipboard with text and a picture pastes its text at an agent, while a picture alone is refused aloud', { tag: '@flow' }, async ({ page }) => {
  const { field, box } = await openAgent(page, 'Iris');
  await field.fill('Cellules : ');
  await caretAt(field, 11);
  // Both text/plain and image/png (spreadsheet copy): text wins, no image refusal.
  await pasteText(field, 'A1\tB1\nA2\tB2', { name: 'table.png', mime: 'image/png' });
  await expect(field).toHaveValue('Cellules : A1\tB1\nA2\tB2');
  await expect(beside(page).locator('[data-part=stopped]')).toHaveCount(0);
  // Long text + image folds as text at an agent.
  await pasteText(field, lines25, { name: 'table.png', mime: 'image/png' });
  await expect(box.locator('[data-part=pasted-chip]')).toHaveCount(1);
  await expect(beside(page).locator('[data-part=stopped]')).toHaveCount(0);

  // Picture alone: refused with clear reason, draft preserved.
  await pasteFile(field, 'ecran.png', 'image/png');
  await expect(beside(page).locator('[data-part=stopped]')).toContainText(/image.*agent|agent.*image/i);
  await expect(field).toBeFocused();
  await page.keyboard.type(' ok');
  await expect(beside(page).locator('[data-part=stopped]')).toHaveCount(0);
});

test('H8: a paste-only agent message in doubt is not reported erased and still offers retry', { tag: '@flow' }, async ({ page }) => {
  const { rig, field, box } = await openAgent(page, 'Iris');
  const { handle } = rig.chat;
  rig.chat.handle = (q) => (q['agent-message'] ? 'timeout' : handle(q));
  await pasteText(field, lines25);
  await expect(box.locator('[data-part=pasted-chip]')).toHaveCount(1);
  await field.press('Enter');
  await expect(beside(page).getByRole('button', { name: 'Vérifier le reçu' })).toBeVisible();
  // Daemon reports no receipt (null message).
  rig.chat.handle = (q) => (q['agent-message'] ? { version: 1, message: null } : handle(q));
  await beside(page).getByRole('button', { name: 'Vérifier le reçu' }).click();
  const stopped = beside(page).locator('[data-part=stopped]');
  await expect(stopped).toContainText('Aucun reçu');
  await expect(stopped).not.toContainText('Le brouillon a été effacé');
  await expect(beside(page).getByRole('button', { name: 'Réessayer le même envoi' })).toBeVisible();
});

test('M3, M4, M5, M6: paste ahead stays under one key, reports refused storage, survives stop, and does not switch subject', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    personal(board);
    board.desktop.chiefStop = true;
  }, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  // Hold first send in flight to test M3, M5, M6.
  const held = rig.holdRequest('message');
  await field.fill('Premier message.');
  await field.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await expect(field).toHaveValue('');

  // M6/N4: paste ahead is kept whole under :next:rich:draft while :next:draft stays free of objects.
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  const keys = await page.evaluate(() => Object.keys(localStorage).filter((k) => k.includes(':next:')));
  expect(keys.every((k) => k.endsWith(':next:rich:draft'))).toBe(true);

  // M5: when storage refuses :next:rich:draft, Chief surfaces the storage warning.
  await page.evaluate(() => {
    const orig = Storage.prototype.setItem;
    (window as unknown as { __origSetItem?: typeof orig }).__origSetItem = orig;
    Storage.prototype.setItem = function (k, v) {
      if (k.endsWith(':next:rich:draft')) throw new DOMException('full', 'QuotaExceededError');
      return orig.call(this, k, v);
    };
  });
  await pasteText(field, lines25b);
  await expect(page.getByText('Le brouillon ne sera pas conservé')).toBeVisible();
  await page.evaluate(() => {
    const orig = (window as unknown as { __origSetItem?: Storage['setItem'] }).__origSetItem;
    if (orig) Storage.prototype.setItem = orig;
  });
  await chips.nth(1).getByRole('button', { name: /Retirer/ }).click();

  // M3: opening a reference while a paste is ahead does not steal the ahead paste into the proposal.
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk] button[data-pull]').first().click();
  await page.getByRole('button', { name: 'En parler à Fleet' }).first().click();
  held.pass();
  await expect(box.locator('[data-part=about]')).toBeVisible();
  await expect(chips).toHaveCount(0);
  await box.locator('[data-part=about]').getByRole('button').click();
  await expect(chips).toHaveCount(1);

  // M4: stopping a pending Chief reply does not overwrite a field holding a new folded paste.
  await chips.getByRole('button', { name: /Retirer/ }).click();
  rig.chat.state.answering = true;
  await field.fill('Message arrêté.');
  await field.press('Enter');
  const stopBtn = box.getByRole('button', { name: 'Arrêter la réponse' });
  await expect(stopBtn).toBeVisible();
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  await stopBtn.click();
  await expect(stopBtn).toBeHidden();
  await expect(field).toHaveValue('');
  await expect(chips).toHaveCount(1);
});

test('a folded paste counts in the limit with the same sentence and blocks sending until trimmed', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const send = box.getByRole('button', { name: 'Envoyer' });
  const says = box.locator('> small');

  const huge = 'x'.repeat(8300);
  await field.fill('Bonjour');
  await pasteText(field, huge);
  await expect(box.locator('[data-part=pasted-chip]')).toHaveCount(1);
  // "Bonjour\n\n" (9 bytes) + 8300 = 8309 -> 117 chars over 8192.
  await expect(says).toHaveText('117 caractères de trop, 8 Ko au plus');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  await expect(send).toBeDisabled();

  await box.locator('[data-part=pasted-chip]').getByRole('button', { name: /Retirer/ }).click();
  await expect(says).toHaveCount(0);
  await expect(send).toBeEnabled();
});

test('a folded paste survives reload and syncs to a second window in Chief', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  await field.fill('Début');
  await pasteText(field, lines25);
  await expect(box.locator('[data-part=pasted-chip]')).toHaveCount(1);

  await page.reload();
  await expect(box.locator('[data-part=pasted-chip]')).toHaveCount(1);
  await expect(box.locator('[data-part=pasted-chip]')).toContainText('25 lignes');
  await expect(field).toHaveValue('Début');

  const second = await page.context().newPage();
  await open(second, undefined, true, true);
  const secondBox = second.locator('[data-part=composer] .composer-box');
  await expect(secondBox.locator('[data-part=pasted-chip]')).toHaveCount(1);
  await secondBox.locator('[data-part=pasted-chip]').getByRole('button', { name: /Retirer/ }).click();
  await expect(secondBox.locator('[data-part=pasted-chip]')).toHaveCount(0);
  await expect(box.locator('[data-part=pasted-chip]')).toHaveCount(0);
  await second.close();
});

test('a folded paste stays isolated per agent across switching and sends whole after words', { tag: '@flow' }, async ({ page }) => {
  const { rig, box: agentBox, field: agentField } = await openAgent(page, 'Iris');
  await agentField.fill('Contexte');
  await pasteText(agentField, lines25);
  await expect(agentBox.locator('[data-part=pasted-chip]')).toHaveCount(1);

  const listForNora = await every(page);
  await listForNora.getByRole('listitem').getByRole('button').filter({ hasText: 'Nora' }).first().click();
  await expect(beside(page).locator('[data-part=pasted-chip]')).toHaveCount(0);

  const listForIris = await every(page);
  await listForIris.getByRole('listitem').getByRole('button').filter({ hasText: 'Iris' }).first().click();
  const irisField = beside(page).getByRole('textbox');
  const irisWake = beside(page).getByRole('button', { name: /^Écrire à l’agent/ });
  await irisField.or(irisWake).first().waitFor();
  if (!(await irisField.count())) await irisWake.click();
  await expect(beside(page).locator('[data-part=pasted-chip]')).toHaveCount(1);
  await irisField.press('Enter');
  await expect(beside(page).locator('[data-part=pasted-chip]')).toHaveCount(0);
  await expect.poll(() => rig.chat.direct.at(-1)?.message).toBe(`Contexte\n\n${lines25}`);
});

test('a folded paste works in NewWork: folds, counts in 64 KiB limit, persists across reload, and launches whole', { tag: '@flow' }, async ({ page }) => {
  const { rig, form, field } = await openNewWork(page);
  const chips = form.locator('[data-part=pasted-chip]');

  await field.fill('Corriger dans web');
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  await expect(chips).toContainText('25 lignes');

  await page.reload();
  await visit(page, 'Usine');
  await page.getByRole('region', { name: 'Usine', exact: true }).getByRole('button', { name: 'Nouveau travail' }).click();
  const reloaded = page.getByRole('form', { name: 'Nouveau travail' });
  await expect(reloaded.locator('[data-part=pasted-chip]')).toHaveCount(1);
  await expect(reloaded.getByLabel('Demande')).toHaveValue('Corriger dans web');

  await pasteText(reloaded.getByLabel('Demande'), 'z'.repeat(65536));
  await expect(reloaded).toContainText(/caractères de trop, 64 Ko au plus/);
  await expect(reloaded.getByRole('button', { name: /^Lancer/ })).toBeDisabled();
  await reloaded.locator('[data-part=pasted-chip]').nth(1).getByRole('button', { name: /Retirer/ }).click();
  await expect(reloaded.getByRole('button', { name: /^Lancer/ })).toBeEnabled();

  await reloaded.getByLabel('Demande').press('Control+Enter');
  await expect
    .poll(() => {
      const started = rig.chat.factory.acted.find((one) => one.act === 'start');
      return started && started.act === 'start' ? started.task : undefined;
    })
    .toBe(`Corriger dans web\n\n${lines25}`);
});

test.describe('phone', () => {
  test.use(small);

  test('a folded paste works on a phone with 44 px touch targets and at least 16 px text', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await open(page, undefined, true, true);
    const box = page.locator('[data-part=composer] .composer-box');
    const field = box.getByRole('textbox', { name: 'Message au Chief' });
    await pasteText(field, lines25);
    const chip = box.locator('[data-part=pasted-chip]');
    await expect(chip).toHaveCount(1);
    const sizes = await chip.evaluate((el) => {
      const [openBtn, removeBtn] = el.querySelectorAll('button');
      return {
        chip: el.getBoundingClientRect().height,
        open: openBtn.getBoundingClientRect().height,
        removeW: removeBtn.getBoundingClientRect().width,
        removeH: removeBtn.getBoundingClientRect().height,
      };
    });
    expect(sizes.chip).toBeGreaterThanOrEqual(44);
    expect(sizes.open).toBeGreaterThanOrEqual(44);
    expect(sizes.removeW).toBeGreaterThanOrEqual(44);
    expect(sizes.removeH).toBeGreaterThanOrEqual(44);

    await chip.getByRole('button', { name: /Lire le texte collé/ }).click();
    const pre = page.getByRole('dialog', { name: 'Texte collé' }).locator('pre');
    await expect(pre).toBeVisible();
    const fontSize = await pre.evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(fontSize).toBeGreaterThanOrEqual(16);
  });
});

test('#498 repairs: send from another window collapses large field, unclosed fence hidden, completion does not scroll page, backward selection and wrap boundary measured right', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, ({ desktop }) => {
    desktop.skills = true;
    desktop.chiefFresh = true;
  }, true, true, {
    prepare(chat) {
      seedMessages(chat, 20);
      chat.turns.at(-1)!.reply = 'Le correctif est prêt.\n\n```ts\nconst secretCode = 42;\nreturn secretCode;';
    },
  });
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const expand = box.getByRole('button', { name: 'Agrandir le champ' });
  const reduce = box.getByRole('button', { name: 'Réduire le champ' });

  await field.fill('Ligne 1\nLigne 2\nLigne 3');
  await expand.click();
  await expect(reduce).toBeVisible();
  await expect(box.locator('[data-part=answers]')).toContainText('Le correctif est prêt.');
  await expect(box.locator('[data-part=answers]')).not.toContainText('secretCode');

  const scroller = page.locator('[data-part=composer]').locator('xpath=ancestor::*[contains(@class, "scroller")]').first();
  const talkBefore = await scroller.evaluate((el) => el.scrollTop);
  await field.fill('Ligne 1\nLigne 2\nLigne 3 /p');
  await caretAt(field, (await field.inputValue()).length);
  await expect(box.getByRole('listbox')).toBeVisible();
  expect(await scroller.evaluate((el) => el.scrollTop)).toBe(talkBefore);
  await field.press('Escape');

  await field.fill('longmot-longmot-longmot-longmot-longmot-longmot-longmot-longmot-longmot-longmot- /p');
  await expect.poll(() => field.evaluate((el: HTMLTextAreaElement) => el.scrollHeight)).toBeGreaterThan(30);
  await caretAt(field, (await field.inputValue()).length);
  await expect(box.getByRole('listbox')).toBeVisible();
  await field.press('Escape');

  const manyLines = Array.from({ length: 45 }, (_, i) => `Ligne ${i + 1}`).join('\n');
  await field.fill(manyLines);
  await field.evaluate((el: HTMLTextAreaElement) => {
    el.setSelectionRange(0, el.value.length, 'backward');
  });
  await reduce.click();
  await expect.poll(() => field.evaluate((el) => el.scrollTop)).toBeLessThan(30);

  await expand.click();
  await expect(reduce).toBeVisible();
  const coveredTop = await scroller.evaluate((el) => el.scrollTop);
  expect(coveredTop).toBeGreaterThan(0);
  await scroller.evaluate((el) => { el.scrollTop = 0; el.dispatchEvent(new Event('scroll')); });
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(coveredTop);

  await field.fill('Message envoyé ailleurs\nLigne 2\nLigne 3');
  const sentBody = await field.inputValue();
  await page.reload();
  await expect(field).toHaveValue(sentBody);
  await expand.click();
  await expect(reduce).toBeVisible();
  rig.chat.turns.push({
    conversation: 'global',
    seq: (rig.chat.turns.at(-1)?.seq ?? 0) + 1,
    previous: rig.chat.turns.at(-1)?.seq ?? 0,
    operation: 'other-win-op',
    recipient: 'chief-of-staff',
    message: sentBody,
    sent: Date.now(),
    reply: 'Reçu.',
    finished: Date.now(),
    state: 'answered',
  } as never);
  await page.evaluate(() => {
    for (const key of Object.keys(localStorage)) if (/:global:(draft|about:draft|pasted:draft)$/.test(key)) localStorage.removeItem(key);
  });
  await poll(page);
  await expect(field).toHaveValue('');
  await expect(reduce).toBeHidden();
});

test('N1: unfolding via insertHTML preserves exact value and clean 3x undo/redo for newlines, 60k chars, and HTML entities', { tag: '@flow' }, async ({ context }) => {
  const samples = [
    Array.from({ length: 25 }, (_, i) => `Ligne ${i + 1}: <a & b>\tval`).join('\n') + '\n',
    '\n' + Array.from({ length: 25 }, (_, i) => `Début ${i + 1}`).join('\n') + '\n',
    Array.from({ length: 2500 }, (_, i) => `Ligne ${i + 1}: <a & b>\t0123456789`).join('\n') + '\n',
  ];
  for (const payload of samples) {
    const page = await context.newPage();
    const { field, form } = await openNewWork(page);
    await field.focus();
    await page.keyboard.type('Bonjour, ');
    await pasteText(field, payload);
    await expect(form.locator('[data-part=pasted-chip]')).toHaveCount(1);
    await page.keyboard.type('regarde.');
    await expect(field).toHaveValue('Bonjour, regarde.');
    await caretAt(field, 9);
    await form.locator('[data-part=pasted-chip]').getByRole('button', { name: /Lire le texte collé/ }).click();
    await page.getByRole('dialog', { name: 'Texte collé' }).getByRole('button', { name: 'Remettre dans le message' }).click();
    const expected = `Bonjour, ${payload}regarde.`;
    await expect(form.locator('[data-part=pasted-chip]')).toHaveCount(0);
    await expect(field).toHaveValue(expected);
    // 3 cycles of (3x Ctrl+Z, 3x Ctrl+Shift+Z): exact words every time, never duplicated.
    for (let cycle = 0; cycle < 3; cycle++) {
      await page.keyboard.press('ControlOrMeta+z');
      await expect(field).toHaveValue('Bonjour, regarde.');
      await page.keyboard.press('ControlOrMeta+z');
      await expect(field).toHaveValue('Bonjour, ');
      await page.keyboard.press('ControlOrMeta+z');
      const afterThreeUndo = await field.inputValue();
      expect(afterThreeUndo === '' || afterThreeUndo === 'B').toBe(true);
      await page.keyboard.press('ControlOrMeta+Shift+z');
      await expect(field).toHaveValue('Bonjour, ');
      await page.keyboard.press('ControlOrMeta+Shift+z');
      await expect(field).toHaveValue('Bonjour, regarde.');
      await page.keyboard.press('ControlOrMeta+Shift+z');
      await expect(field).toHaveValue(expected);
    }
    await page.evaluate(() => localStorage.clear());
    await page.close();
  }
});

test('A folded text goes back whole into the message when blank lines or a NUL end it', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');
  for (const text of [`\n\n${lines25}\n\n\n`, '\n'.repeat(40), `${lines25}\0\n\n`]) {
    await field.fill('Avant ');
    await pasteText(field, text);
    await chips.getByRole('button', { name: /Lire le texte collé/ }).click();
    await page.getByRole('dialog', { name: 'Texte collé' }).getByRole('button', { name: 'Remettre dans le message' }).click();
    await expect(chips).toHaveCount(0);
    expect(await field.inputValue()).toBe(`Avant ${text.replace('\0', '')}`);
    await page.keyboard.press('ControlOrMeta+z');
    await expect(chips).toHaveCount(1);
    await expect(field).toHaveValue('Avant ');
    await chips.getByRole('button', { name: /Retirer/ }).click();
  }
});

test('N2: Ctrl+Z after a chip act is forgotten when another window changed the field value', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const boxA = page.locator('[data-part=composer] .composer-box');
  const fieldA = boxA.getByRole('textbox', { name: 'Message au Chief' });
  const second = await page.context().newPage();
  await open(second, undefined, true, true);
  const boxB = second.locator('[data-part=composer] .composer-box');
  const fieldB = boxB.getByRole('textbox', { name: 'Message au Chief' });

  // Case 1: unfold in A, edit in B, Ctrl+Z in A must NOT erase B's text.
  await fieldA.fill('Un ');
  await pasteText(fieldA, lines25);
  await caretAt(fieldA, 3);
  await boxA.locator('[data-part=pasted-chip]').getByRole('button', { name: /Lire le texte collé/ }).click();
  await page.getByRole('dialog', { name: 'Texte collé' }).getByRole('button', { name: 'Remettre dans le message' }).click();
  await expect(fieldB).toHaveValue(`Un ${lines25}`);
  await fieldB.fill(`Un ${lines25} suite de B`);
  await expect(fieldA).toHaveValue(`Un ${lines25} suite de B`);
  await fieldA.focus();
  await page.keyboard.press('ControlOrMeta+z');
  await expect(fieldA).toHaveValue(/suite de B/);
  await expect(fieldB).toHaveValue(/suite de B/);

  // Case 2: paste replacing selection in A, edit in B, Ctrl+Z in A must NOT overwrite B's text.
  await fieldA.fill('Avant milieu après');
  await fieldA.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(6, 12));
  await pasteText(fieldA, chars1500);
  await expect(fieldB).toHaveValue('Avant  après');
  await fieldB.fill('Écrit par B');
  await expect(fieldA).toHaveValue('Écrit par B');
  await fieldA.focus();
  await page.keyboard.press('ControlOrMeta+z');
  await expect(fieldA).toHaveValue('Écrit par B');
  await second.close();
});

test('N3: two windows on the same agent never double ahead text or show verify banner during a normal send', { tag: '@flow' }, async ({ page }) => {
  // Thirty sends in two windows take a slow machine more than the 30 s of a test.
  test.slow();
  const { rig, field: fieldA } = await openAgent(page, 'Iris');
  const second = await page.context().newPage();
  await day(second, morning());
  const listB = await every(second);
  await listB.getByRole('listitem').getByRole('button').filter({ hasText: 'Iris' }).first().click();
  const fieldB = beside(second).getByRole('textbox');
  const wakeB = beside(second).getByRole('button', { name: /^Écrire à l’agent/ });
  await fieldB.or(wakeB).first().waitFor();
  if (!(await fieldB.count())) await wakeB.click();

  for (let i = 0; i < 30; i++) {
    const held = rig.holdRequest('agent-message');
    await fieldA.fill(`Msg ${i}`);
    await fieldA.press('Enter');
    await expect.poll(held.waiting).toBe(true);
    // LOW: second window must NOT display "Envoi à vérifier" during a normal send in window A.
    await expect(beside(second).locator('[data-part=stopped]')).toHaveCount(0);
    await fieldA.fill(`suite-${i}`);
    held.pass();
    for (const one of [fieldA, fieldB]) await expect(one).toHaveValue(`suite-${i}`);
    await fieldA.fill('');
  }
  await second.close();
});

test('N4: :next:draft stays a plain string while a rich ahead draft with chips goes whole under :next:rich:draft', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  const held = rig.holdRequest('message');
  await field.fill('Premier.');
  await field.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await field.fill('Un');
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);

  const storage = await page.evaluate(() => {
    const plainKey = Object.keys(localStorage).find((k) => k.endsWith(':next:draft'));
    const richKey = Object.keys(localStorage).find((k) => k.endsWith(':next:rich:draft'));
    return {
      plain: plainKey ? JSON.parse(localStorage.getItem(plainKey)!) : null,
      rich: richKey ? JSON.parse(localStorage.getItem(richKey)!) : null,
    };
  });
  expect(storage.plain === null || typeof storage.plain === 'string').toBe(true);
  expect(storage.rich?.words).toBe('Un');
  expect(storage.rich?.pastes).toHaveLength(1);
  held.pass();
  await expect(field).toHaveValue('Un');
  await expect(chips).toHaveCount(1);
  await expect(field).not.toHaveValue(/\[object Object\]/);
});

test('N5: unfolding inserts at selectionEnd without replacing selected text', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  await field.fill('Mes mots');
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  await field.focus();
  await field.press('ControlOrMeta+a');
  await chips.getByRole('button', { name: /Lire le texte collé/ }).click();
  await page.getByRole('dialog', { name: 'Texte collé' }).getByRole('button', { name: 'Remettre dans le message' }).click();
  await expect(chips).toHaveCount(0);
  await expect(field).toHaveValue(`Mes mots${lines25}`);
});

test('N6: UndoLine after removing an ahead chip stays when the send receipt arrives', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  const held = rig.holdRequest('message');
  await field.fill('Premier.');
  await field.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await pasteText(field, lines25);
  await expect(chips).toHaveCount(1);
  await chips.getByRole('button', { name: /Retirer/ }).click();
  await expect(chips).toHaveCount(0);
  const undoStatus = page.locator('[data-part=composer] [role=status]').filter({ hasText: 'Texte collé retiré' });
  await expect(undoStatus).toBeVisible();

  held.pass();
  await expect(undoStatus).toBeVisible();
  await field.focus();
  await page.keyboard.press('ControlOrMeta+z');
  await expect(chips).toHaveCount(1);
});

test('N7: closing an expanded composer keeps the view at the end when a long reply arrived', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, {
    prepare(chat) {
      seedMessages(chat, 15);
    },
  });
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const scroller = page.locator('[data-part=composer]').locator('xpath=ancestor::*[contains(@class, "scroller")]').first();
  await expect.poll(() => scroller.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThanOrEqual(2);

  await field.fill('Ligne 1\nLigne 2\nLigne 3');
  await box.getByRole('button', { name: 'Agrandir le champ' }).click();
  await expect(box.getByRole('button', { name: 'Réduire le champ' })).toBeVisible();

  // Long reply arrives while composer is expanded.
  rig.chat.turns.push({
    conversation: 'global',
    seq: (rig.chat.turns.at(-1)?.seq ?? 0) + 1,
    previous: rig.chat.turns.at(-1)?.seq ?? 0,
    operation: 'long-reply-op',
    recipient: 'chief-of-staff',
    message: 'Question',
    sent: Date.now(),
    reply: Array.from({ length: 60 }, (_, i) => `Paragraphe ${i + 1} de la longue réponse du Chief.`).join('\n\n'),
    finished: Date.now(),
    state: 'answered',
  } as never);
  await poll(page);
  await box.getByRole('button', { name: 'Réduire le champ' }).click();
  await expect.poll(() => scroller.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThanOrEqual(2);
});

test('LOW: two removals in a row restore both chips in reverse order on two Ctrl+Z without touching typed words', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const box = page.locator('[data-part=composer] .composer-box');
  const field = box.getByRole('textbox', { name: 'Message au Chief' });
  const chips = box.locator('[data-part=pasted-chip]');

  await field.focus();
  await page.keyboard.type('Mes mots');
  await pasteText(field, lines25);
  await pasteText(field, lines25b);
  await expect(chips).toHaveCount(2);

  // Remove first, then remove second.
  await chips.nth(0).getByRole('button', { name: /Retirer/ }).click();
  await expect(chips).toHaveCount(1);
  await chips.nth(0).getByRole('button', { name: /Retirer/ }).click();
  await expect(chips).toHaveCount(0);

  // Two Ctrl+Z bring both back, last removed first, without removing "Mes mots".
  await page.keyboard.press('ControlOrMeta+z');
  await expect(chips).toHaveCount(1);
  await expect(field).toHaveValue('Mes mots');
  await page.keyboard.press('ControlOrMeta+z');
  await expect(chips).toHaveCount(2);
  await expect(field).toHaveValue('Mes mots');
  // Verify original order preserved: chip 0 is lines25, chip 1 is lines25b.
  await chips.nth(0).getByRole('button', { name: /Lire le texte collé/ }).click();
  await expect(page.getByRole('dialog', { name: 'Texte collé' }).locator('pre')).toHaveText(lines25);
  await page.keyboard.press('Escape');
  await chips.nth(1).getByRole('button', { name: /Lire le texte collé/ }).click();
  await expect(page.getByRole('dialog', { name: 'Texte collé' }).locator('pre')).toHaveText(lines25b);
});
