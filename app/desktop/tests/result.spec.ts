import { expect, test, type Page } from '@playwright/test';
import type { ResultView } from '../src/proofs';
import { faint, filled, journal, open, result, secondClick } from './rig';

const tally = (page: Page) => page.locator('[data-part=tally]');
const top = async (page: Page, text: string) =>
  (await page.getByRole('dialog').getByText(text, { exact: true }).first().boundingBox())!.y;

test('the result says what was checked before showing it', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer } = await result(page);
  const title = dialog.getByRole('heading', { level: 1 });
  await expect(title).toHaveText('Résultat livré');
  await expect(title).toBeFocused();
  await expect(dialog).toContainText('atelier/portail #42 · Affiner les droits');
  await expect(tally(page)).toHaveText('2 réussis · 1 bloqué');

  // Failures come from the checks, not from a percentage.
  peer.flags.detail = 'unavailable';
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText(/consultation seule/)).toBeVisible();
  await expect(tally(page)).toHaveText('2 réussis · 1 bloqué');
  await expect(title).toHaveText('Résultat livré');
  for (const detail of ['unlinked', 'ambiguous']) {
    peer.flags.detail = detail;
    await dialog.getByText('Recharger le résultat').click();
    await expect(tally(page)).toHaveText('Bilan inconnu');
    await expect(title).toHaveText('Résultat de la PR');
    await expect(dialog.getByText('livré')).toHaveCount(0);
  }
});

test('after a push, what must be replayed comes first', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer } = await result(page);
  const hint = dialog.getByText('Tu peux préparer la demande. Pour l’envoyer, publie d’abord les vérifications à jour dans la PR.');
  await expect(dialog.locator('[data-part=repeat]')).toHaveCount(0);
  peer.flags.verified = true;
  await dialog.getByText('Préparer la section Vérifications').click();
  await dialog.getByText('Publier sur la PR').click();
  await expect(dialog.getByText(/Publication confirmée/).first()).toBeVisible();
  await expect(hint).toHaveCount(0);

  peer.push();
  await dialog.getByText('Recharger le résultat').click();
  await expect(tally(page)).toHaveText('Aucun scénario vérifié sur cette révision · 3 à rejouer');
  const replay = await top(page, 'À rejouer sur cette révision');
  expect(replay).toBeLessThan(await top(page, 'Demander une review'));
  expect(replay).toBeLessThan(await top(page, 'Vérifications précédentes'));
  // The condition is told next to the button, before any click. The daemon still decides.
  await expect(hint).toBeVisible();
  const [note, button] = [
    await hint.boundingBox(),
    await dialog.getByText('Demander une review').boundingBox(),
  ];
  expect(Math.abs(note!.y - button!.y)).toBeLessThan(60);
  await expect(dialog.getByText('Demander une review')).toBeEnabled();

  await dialog.getByText('Demander une review').click();
  await dialog.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await expect(dialog.getByText('Relire la demande')).toBeEnabled();
});

for (const [width, height, root] of [
  [900, 720, 16],
  [360, 640, 16],
  [900, 720, 32],
] as const)
  test(
    `AC-3 · the header and the footer stay in place at ${width} px and ${root} px`,
    { tag: '@component' },
    async ({ page }) => {
      await page.setViewportSize({ width, height });
      const { dialog } = await result(page);
      await page.addStyleTag({ content: `:root { font-size: ${root}px }` });
      const footer = dialog.getByText('Préparer la section Vérifications');
      const close = dialog.getByText('Fermer', { exact: true });
      const before = [await close.boundingBox(), await footer.boundingBox()];
      const scroller = dialog.getByText('Navigation sur mobile');
      await scroller.scrollIntoViewIfNeeded();
      await expect(scroller).toBeInViewport();
      expect([await close.boundingBox(), await footer.boundingBox()]).toEqual(before);
      for (const box of before) {
        expect(box!.x).toBeGreaterThanOrEqual(0);
        expect(box!.x + box!.width).toBeLessThanOrEqual(width);
        expect(box!.y).toBeGreaterThanOrEqual(0);
        expect(box!.y + box!.height).toBeLessThanOrEqual(height);
      }
      expect(await dialog.evaluate((el) => el.scrollHeight <= el.clientHeight)).toBe(true);
      const overflow = await dialog.evaluate((el) =>
        [...el.querySelectorAll('*')].some(
          (x) => getComputedStyle(x).overflowY === 'auto' && x.scrollWidth > x.clientWidth + 1,
        ),
      );
      expect(overflow).toBe(false);
    },
  );

test('9A-1 · preparing the section never publishes it unread', { tag: '@flow' }, async ({ page }) => {
  const { dialog, chat } = await result(page);
  const calls = journal(chat);
  const sent = () => calls.filter((q) => q.proof?.action === 'publish').length;
  const publish = dialog.getByRole('button', { name: 'Publier sur la PR' });
  await dialog.getByText('Préparer la section Vérifications').dblclick();
  await expect(publish).toBeEnabled();
  await secondClick(page, publish);
  await expect(publish).toBeVisible();
  expect(sent()).toBe(0);
  await publish.click();
  await expect.poll(sent).toBe(1);
});

test('9A-1 · opening a complete observation never records it', { tag: '@flow' }, async ({ page }) => {
  const { dialog, chat } = await result(page);
  const calls = journal(chat);
  const sent = () => calls.filter((q) => q.proof?.action === 'record').length;
  const add = dialog.getByRole('button', { name: 'Ajouter une vérification' });
  const record = dialog.getByRole('button', { name: 'Enregistrer mon observation' });
  await add.click();
  for (const name of ['Scénario', 'Étapes suivies', 'Comportement observé'])
    await dialog.getByLabel(name).fill(name);
  expect(await filled(page)).toEqual(['Enregistrer mon observation']);
  await dialog.getByText('Plus tard').click();
  // The kept draft is complete: its button is ready at once, where the first click was.
  await add.dblclick();
  if (await record.count()) await secondClick(page, record);
  expect(sent()).toBe(0);
  if (!(await record.count())) await add.click();
  await record.click();
  await expect.poll(sent).toBe(1);
});

for (const name of ['sharing', 'publishing'] as const)
  test(`9B-R1 · ${name} is read again once the proofs are back`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    let proofs = true;
    const { chat } = await open(page, (b) => void (b.desktop.proofs = proofs), true, true);
    const dialog = page.getByRole('dialog');
    const title = dialog.getByRole('heading', { level: 1 });
    await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    await dialog.getByText('Voir les captures').click();
    const calls = journal(chat);
    const [prepare, act] =
      name === 'sharing'
        ? ['Préparer le partage des captures', 'Partager ces deux captures']
        : ['Préparer la section Vérifications', 'Publier sur la PR'];
    await dialog.getByText(prepare).click();
    await expect(dialog.getByText(act)).toBeEnabled();

    proofs = false;
    await page.clock.fastForward(5100);
    await expect(title).toHaveText('Demande de review');
    proofs = true;
    await page.clock.fastForward(5100);
    // The same result is back, without the approval prepared before the loss.
    await expect(title).toHaveText('Résultat livré');
    await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
    await expect(dialog.getByText(act)).toHaveCount(0);
    expect(calls.filter((q) => ['share', 'publish'].includes(q.proof?.action ?? ''))).toEqual([]);
    await dialog.getByText(prepare).click();
    await expect(dialog.getByText(act)).toBeEnabled();
  });

test('T3 · an observation frozen by an outage has no main action', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  let proofs = true;
  const { chat } = await open(page, (b) => void (b.desktop.proofs = proofs), true, true);
  const dialog = page.getByRole('dialog');
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await dialog.getByText('Demander une correction').click();
  await dialog.getByLabel('Ce qui doit changer').fill('Revoir la marge');
  expect(await filled(page)).toEqual(['Envoyer à l’agent']);
  proofs = false;
  await page.clock.fastForward(5100);
  await expect(dialog.getByLabel('Ce qui doit changer')).toHaveCount(0);
  chat.proofs.flags.detail = 'unavailable';
  proofs = true;
  await page.clock.fastForward(5100);
  await expect(dialog.getByText(/consultation seule/)).toBeVisible();
  // What was typed is still there, only nothing can be sent.
  await expect(dialog.getByLabel('Ce qui doit changer')).toHaveValue('Revoir la marge');
  await expect(dialog.getByText('Envoyer à l’agent')).toBeDisabled();
  expect(await filled(page)).toEqual([]);
});

/** The tones of the counts, whether each one is written in its colour, and its ground. */
const tones = (page: Page) =>
  tally(page)
    .locator('[data-tone]')
    .evaluateAll((all) =>
      all.map((el) => {
        const probe = document.body.appendChild(document.createElement('i'));
        probe.style.color = `var(--${el.getAttribute('data-tone')})`;
        const named = getComputedStyle(probe).color;
        probe.remove();
        const { color, backgroundColor } = getComputedStyle(el);
        return [el.getAttribute('data-tone'), color === named, backgroundColor];
      }),
    );

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `G11 · the balance shows each count in its tone, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      const { dialog, chat } = await result(page);
      await expect(tally(page)).toHaveText('2 réussis · 1 bloqué');
      expect(await tones(page)).toEqual([
        ['success', true, 'rgba(0, 0, 0, 0)'],
        ['warning', true, 'rgba(0, 0, 0, 0)'],
      ]);
      // A hidden separator keeps the sentence whole without a box that overflows.
      expect(
        await tally(page)
          .locator('.sr-only')
          .evaluateAll((all) => all.map((el) => el.scrollWidth - el.clientWidth)),
      ).toEqual([0]);

      const original = chat.handle;
      chat.handle = (q) => {
        const reply = original(q);
        if (!q.proof || !reply || typeof reply !== 'object' || !('current' in reply)) return reply;
        const view = structuredClone(reply) as unknown as ResultView;
        view.current[1].check.result = 'failed';
        return view as unknown as typeof reply;
      };
      await dialog.getByText('Recharger le résultat').click();
      await expect(tally(page)).toHaveText('1 réussi · 1 en échec · 1 bloqué');
      expect((await tones(page)).map(([tone]) => tone)).toEqual(['success', 'destructive', 'warning']);
      const failure = dialog.locator('section [data-tone=destructive]');
      await expect(failure).toHaveText('Échec');
      expect(await faint(page, 'texts')).toEqual([]);
    },
  );

test(
  'G11 · an observation and the help of a field keep their distance',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog } = await result(page);
    const before = dialog.locator('figure').filter({ hasText: 'Action absente du menu.' });
    await expect(before).toHaveCSS('padding-top', '12px');
    await expect(before).toHaveCSS('border-top-width', '1px');
    await dialog.getByText('Demander une review').click();
    await expect(dialog.getByRole('button', { name: 'Actualiser la demande' })).toHaveAttribute(
      'data-variant',
      'ghost',
    );
    const field = (await dialog.getByLabel('Message de review').boundingBox())!;
    const help = (await dialog.getByText(/Sans barre oblique/).boundingBox())!;
    expect(help.y - field.y - field.height).toBeGreaterThanOrEqual(4);
    expect(help.y - field.y - field.height).toBeLessThanOrEqual(8);
  },
);

test('G8 · jump from the tally to the current blocked observation', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await page.clock.install();
  const { dialog, chat } = await result(page);
  const calls = journal(chat);
  const jump = tally(page).getByRole('button', { name: /bloqué/ });
  await jump.focus();
  await page.keyboard.press('Enter');
  const target = dialog.getByRole('heading', { name: 'Navigation sur mobile' });
  await expect(target).toBeFocused();
  await expect(target).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByText('Aucun appareil tactile disponible.')).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByText('Révision 1eea25e8', { exact: true })).toBeInViewport({ ratio: 1 });
  const before = await target.boundingBox();
  await page.clock.fastForward(5100);
  await expect(target).toBeFocused();
  expect(await target.boundingBox()).toEqual(before);
  expect(calls.filter(q => q.review || q.proof)).toEqual([]);
});

test('G8 · distinguish and copy colliding tested and historical heads', { tag: '@flow' }, async ({ page }) => {
  const { dialog, chat } = await result(page);
  const original = chat.handle;
  const head = '1eea25e893388db5b4cb999009c2860dbabca7f9';
  const other = head.slice(0, 11) + '0'.repeat(29);
  chat.handle = q => {
    const reply = original(q);
    if (!q.proof || !reply || typeof reply !== 'object' || !('current' in reply)) return reply;
    const view = structuredClone(reply) as unknown as ResultView;
    view.history = [{ ...view.current[0], id: 99, head: other }];
    return view as unknown as typeof reply;
  };
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText('Révision ' + head.slice(0, 12), { exact: true })).toBeVisible();
  await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', {
    value: { writeText: (s: string) => document.body.dataset.copied = s },
  }));
  await dialog.getByRole('button', { name: 'Copier la révision ' + head }).first().click();
  await expect(page.locator('body')).toHaveAttribute('data-copied', head);
  await dialog.getByText('Vérifications précédentes').click();
  await expect(dialog.getByText('Révision ' + other.slice(0, 12), { exact: true })).toBeVisible();
});

test('lifting the block of a lost publication waits on its button', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer, holdRequest } = await result(page);
  peer.flags.rejectedPatch = true;
  await dialog.getByText('Préparer la section Vérifications').click();
  await dialog.getByRole('button', { name: 'Publier sur la PR' }).click();
  await dialog.getByRole('button', { name: 'Vérifier la publication' }).click();
  const lift = dialog.getByRole('button', { name: 'Relire la PR et lever le blocage' });
  await expect(lift).toBeEnabled();
  const held = holdRequest('proof');
  await lift.click();
  const waits = dialog.locator('button[data-waiting]');
  await expect(waits).toHaveAccessibleName('Lecture…');
  await expect(waits).toBeFocused();
  held.pass();
  await expect(dialog.getByRole('heading', { name: 'Publication non retrouvée' })).toHaveCount(0);
  await expect(dialog.getByText('Préparer la section Vérifications')).toBeVisible();
});

test('the wait of a publication ends with its button', { tag: '@flow' }, async ({ page }) => {
  const { dialog, holdRequest } = await result(page);
  await dialog.getByText('Préparer la section Vérifications').click();
  const publish = dialog.getByRole('button', { name: 'Publier sur la PR' });
  await expect(publish).toBeVisible();
  const sent = holdRequest('proof');
  await publish.press('Enter');
  const waits = dialog.locator('button[data-waiting]');
  await expect(waits).toHaveAccessibleName('Publication…');
  await expect(waits).toBeFocused();
  sent.pass();
  const read = holdRequest('proof');
  await expect.poll(read.waiting).toBe(true);
  await expect(dialog.getByRole('button', { name: 'Préparer la section Vérifications' })).toBeVisible();
  await expect(waits).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest('[role=dialog]'))).toBe(true);
  read.pass();
  await expect(dialog.getByRole('button', { name: 'Préparer la section Vérifications' })).toBeEnabled();
});

test('A result gives the cause of a reading that failed', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { dialog, options } = await result(page);
  options.failure = 'timeout';
  await page.clock.fastForward(5100);
  await expect(dialog.getByText('Fleet ne répond pas · envoi suspendu')).toBeVisible();
});

test('G8 · reconnecting cannot restore consent to publish', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { dialog, chat, state } = await result(page);
  const calls = journal(chat);
  await dialog.getByText('Préparer la section Vérifications').click();
  await expect(dialog.getByText('Publier sur la PR')).toBeEnabled();
  state.offline = true;
  await page.clock.fastForward(5100);
  await expect(dialog.getByText(/Hors connexion/)).toBeVisible();
  state.offline = false;
  await page.clock.fastForward(10100);
  await expect(dialog.getByText(/Hors connexion/)).toHaveCount(0);
  await expect(dialog.getByText('Publier sur la PR')).toHaveCount(0);
  expect(calls.filter(q => q.proof?.action === 'publish')).toEqual([]);
});

test('G8 · a foreign observation never enters the current tally', { tag: '@flow' }, async ({ page }) => {
  const { dialog, chat } = await result(page);
  const original = chat.handle;
  chat.handle = q => {
    const reply = original(q);
    if (!q.proof || !reply || typeof reply !== 'object' || !('current' in reply)) return reply;
    const view = structuredClone(reply) as unknown as ResultView;
    view.current[2].head = 'e'.repeat(40);
    view.current[2].check.title = 'Foreign check';
    return view as unknown as typeof reply;
  };
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText(/consultation seule/)).toBeVisible();
  await expect(dialog.getByText('Foreign check')).toHaveCount(0);
  await expect(dialog.getByText('Préparer la section Vérifications')).toBeDisabled();
});

test('G8 · a late publication preview cannot cross an outage', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { dialog, chat, state, holdRequest } = await result(page);
  const calls = journal(chat);
  const held = holdRequest('proof');
  await dialog.getByText('Préparer la section Vérifications').click();
  await expect.poll(held.calls).toBe(1);
  state.offline = true;
  await page.clock.fastForward(5100);
  await expect(dialog.getByText(/Hors connexion/)).toBeVisible();
  state.offline = false;
  await page.clock.fastForward(10100);
  await expect(dialog.getByText(/Hors connexion/)).toHaveCount(0);
  held.release({ version: 1, state: 'prepared', visibility: 'PRIVATE', preview: 'late', markdown: 'old' });
  await expect(dialog.locator('button[data-waiting]')).toHaveCount(0);
  await expect(dialog.getByText('Publier sur la PR')).toHaveCount(0);
  expect(calls.filter(q => q.proof?.action === 'publish')).toEqual([]);
});

test('I3 · a different listed revision is identified on the first result read', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const tested = '1eea25e893388db5b4cb999009c2860dbabca7f9';
  let listed = tested.slice(0, 10) + 'a'.repeat(30);
  const rig = await open(page, b => {
    b.prs!.groups![0].items[0].head = listed;
  }, true, true);
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  const dialog = page.getByRole('dialog');
  const notice = dialog.locator('[data-part=revision-difference]');
  await expect(notice).toContainText('GitHub indique une autre révision · ' + listed.slice(0, 11));
  await expect(notice).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByText('Révision ' + tested.slice(0, 11), { exact: true })).toBeVisible();
  listed = tested;
  await page.clock.fastForward(5100);
  await expect(notice).toHaveCount(0);
  await expect(dialog.getByText('Révision ' + tested.slice(0, 8), { exact: true })).toBeVisible();
  expect(rig.chat.turns).toHaveLength(0);
});
