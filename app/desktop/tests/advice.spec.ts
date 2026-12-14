import { test, expect } from '@playwright/test';
import { open, filled } from './rig';
import { activity } from './activity';

test('Advice survives a lost approval reply without sending twice', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(
    page,
    (b) => {
      activity(b, false);
      b.desktop.advice = true;
      b.desktop.approveAdvice = true;
      b.desktop.missions[0].root = 'Navigation';
    },
    true,
  );
  const ask = rig.holdRequest('advice');
  await page.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
  await expect.poll(ask.calls).toBe(1);
  const id = await page.evaluate(
    () =>
      JSON.parse(localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!)!).id,
  );
  expect(id).toBeTruthy();
  const reply = {
    root: 'Navigation',
    turn: { operation: id, state: 'answered', reply: '**Le raccourci échoue.**' },
    proposal: {
      revision: 'rev',
      instruction: '**Isoler le test.**',
      effect: 'Identifier la cause.',
      targets: ['Navigation', 'Tests'],
    },
  };
  ask.release(reply);
  await expect(page.getByText('**Isoler le test.**', { exact: true })).toBeVisible();
  await expect(page.locator('strong').filter({ hasText: 'Le raccourci échoue.' })).toBeVisible();
  expect(await filled(page)).toEqual(['Approuver la recommandation']);
  const approval = rig.holdRequest('approve-advice');
  const button = page.getByRole('button', { name: 'Approuver la recommandation' });
  await button.dispatchEvent('click', { detail: 2 });
  expect(approval.calls()).toBe(0);
  await button.click();
  await expect.poll(approval.calls).toBe(1);
  const receipt = rig.holdRequest('operation');
  approval.release('timeout');
  await page.getByRole('button', { name: 'Vérifier le reçu' }).click();
  await expect.poll(receipt.calls).toBe(1);
  receipt.release({ ...reply, deliveries: { Navigation: 'queued', Tests: 'unavailable' } });
  await expect(page.getByText('Navigation · En file')).toBeVisible();
  await expect(page.getByText('Tests · Indisponible')).toBeVisible();
  await expect(button).toHaveCount(0);
  expect(approval.calls()).toBe(1);
});

test(
  'A private refusal retires the mission action for this connection',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        activity(b, false);
        b.desktop.advice = true;
        b.desktop.approveAdvice = true;
        b.desktop.missions[0].root = 'Navigation';
      },
      true,
    );
    const ask = page.getByRole('button', { name: 'Demander conseil à Fleet' });
    await ask.click();
    const approval = page.getByRole('button', { name: 'Approuver la recommandation' });
    await expect(approval).toBeVisible();
    rig.options.refuse = true;
    await approval.click();
    await expect(page.getByRole('region', { name: 'Conseil de Fleet' })).toHaveCount(0, { timeout: 2000 });
    await rig.refresh();
    await expect(ask).toHaveCount(0);
  },
);

test(
  'Advice and approval survive leaving the mission and keep the free draft',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        activity(b, false);
        b.desktop.advice = true;
        b.desktop.approveAdvice = true;
        b.desktop.missions[0].root = 'Navigation';
      },
      true,
    );
    const talk = page.getByRole('button', { name: 'Ouvrir la conversation', exact: true });
    const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
    await talk.click();
    await composer.fill('À vérifier');
    await page.getByRole('navigation').getByRole('button', { name: 'Fil', exact: true }).click();
    await page.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
    const approval = page.getByRole('button', { name: 'Approuver la recommandation' });
    await expect(approval).toBeVisible();
    expect(rig.chat.turns).toHaveLength(1);
    const rows = page.getByRole('region', { name: 'Missions en cours' }).getByRole('button');
    await rows.nth(1).click();
    await expect(approval).toHaveCount(0);
    await rows.first().click();
    await approval.click();
    await expect(page.getByText('Tests · En file')).toBeVisible();
    await rows.nth(1).click();
    await rows.first().click();
    await expect(page.getByText('Tests · En file')).toBeVisible();
    expect(rig.chat.turns).toHaveLength(1);
    await talk.click();
    await expect(composer).toHaveValue('À vérifier');
    await expect(
      page
        .getByRole('region', { name: 'Avec Fleet' })
        .getByText('La flèche haut ferme le menu.', { exact: true }),
    ).toBeVisible();
  },
);

for (const enabled of [false, true]) {
  test(`Ask again without approving · approval ${enabled}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        activity(b, false);
        b.desktop.advice = true;
        b.desktop.approveAdvice = enabled;
        b.desktop.missions[0].root = 'Navigation';
      },
      true,
    );
    const section = page.getByRole('region', { name: 'Conseil de Fleet' });
    const approval = rig.holdRequest('approve-advice');
    await section.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
    await expect(section.getByText('La flèche haut ferme le menu.')).toBeVisible();
    await expect(section.getByRole('button', { name: 'Approuver la recommandation' })).toHaveCount(
      enabled ? 1 : 0,
    );
    await section.getByRole('button', { name: 'Demander un nouveau conseil' }).click({ timeout: 2000 });
    await expect.poll(() => rig.chat.turns.length).toBe(2);
    expect(approval.calls()).toBe(0);
  });
}

test(
  'An early missing receipt keeps the same request through a pause',
  { tag: '@flow' },
  async ({ page }) => {
    let paused = false;
    const rig = await open(
      page,
      (b) => {
        activity(b, false);
        b.paused = paused;
        b.desktop.missions[0].id = 'ticket:outside-window';
        b.desktop.advice = true;
        b.desktop.approveAdvice = true;
        b.desktop.missions[0].root = 'Navigation';
      },
      true,
    );
    const section = page.getByRole('region', { name: 'Conseil de Fleet' });
    const held = rig.holdRequest('advice');
    await section.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
    await expect.poll(held.calls).toBe(1);
    const id = await page.evaluate(
      () =>
        JSON.parse(localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!)!).id,
    );
    expect(id).toBeTruthy();
    held.release('timeout');
    const read = section.getByRole('button', { name: 'Vérifier le reçu' });
    paused = true;
    await rig.refresh();
    await read.click();
    const retry = section.getByRole('button', { name: 'Réessayer la même demande' });
    await expect(retry).toBeDisabled();
    await expect(read).toBeEnabled();
    paused = false;
    await rig.refresh();
    await retry.click();
    const approve = section.getByRole('button', { name: 'Approuver la recommandation' });
    await expect(approve).toBeVisible();
    expect(rig.chat.turns.map((t) => t.operation)).toEqual([id]);
    expect(rig.chat.turns[0].conversation).toBe('a');
    paused = true;
    await rig.refresh();
    await expect(approve).toBeDisabled();
    await expect(section.getByRole('button', { name: 'Demander un nouveau conseil' })).toBeDisabled();
    paused = false;
    await rig.refresh();
    await expect(approve).toBeEnabled();
    const raced = rig.holdRequest('approve-advice');
    await approve.click();
    await expect.poll(raced.calls).toBe(1);
    raced.release('rejected');
    await read.click();
    await expect(approve).toBeEnabled();
    expect(rig.chat.turns).toHaveLength(1);
  },
);

for (const retry of [false, true]) {
  test(
    `A declined renewal leaves the original proposal available · retry ${retry}`,
    { tag: '@flow' },
    async ({ page }) => {
      const rig = await open(
        page,
        (b) => {
          activity(b, false);
          b.desktop.advice = true;
          b.desktop.approveAdvice = true;
          b.desktop.missions[0].root = 'Navigation';
        },
        true,
      );
      const section = page.getByRole('region', { name: 'Conseil de Fleet' });
      await section.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
      const renewal = rig.holdRequest('advice');
      await section.getByRole('button', { name: 'Demander un nouveau conseil' }).click();
      await expect.poll(renewal.calls).toBe(1);
      if (retry) {
        renewal.release('timeout');
        await expect(section.getByRole('button', { name: 'Vérifier le reçu' })).toBeVisible();
        const list = page.getByRole('region', { name: 'Missions en cours' }).getByRole('button');
        await list.nth(1).click();
        await list.first().click();
        const held = rig.holdRequest('advice');
        await section.getByRole('button', { name: 'Réessayer la même demande' }).click();
        await expect.poll(held.calls).toBe(1);
        held.release('rejected');
      } else {
        renewal.release('rejected');
      }
      await expect(section.getByText('La flèche haut ferme le menu.')).toBeVisible({ timeout: 2000 });
      await expect(section.getByText('Nouvelle demande refusée. Conseil précédent conservé.')).toBeVisible();
      const rows = page.getByRole('region', { name: 'Missions en cours' }).getByRole('button');
      await rows.nth(1).click();
      await rows.first().click();
      await section.getByRole('button', { name: 'Approuver la recommandation' }).click();
      await expect(section.getByText('Tests · En file')).toBeVisible();
      expect(rig.chat.turns).toHaveLength(1);
    },
  );
}

test('Advice waits for the responsible agent to start', { tag: '@flow' }, async ({ page }) => {
  let starting = true;
  const rig = await open(
    page,
    (b) => {
      activity(b, false);
      b.desktop.advice = true;
      const mission = b.desktop.missions[0];
      mission.root = 'Navigation';
      if (starting) mission.members[0].state = 'starting';
    },
    true,
  );
  const ask = page.getByRole('button', { name: 'Demander conseil à Fleet' });
  await expect(ask).toBeDisabled();
  starting = false;
  await rig.refresh();
  await expect(ask).toBeEnabled();
  const send = rig.holdRequest('advice');
  await ask.click();
  await expect.poll(send.calls).toBe(1);
  send.release('timeout');
  const read = page.getByRole('button', { name: 'Vérifier le reçu' });
  await expect(read).toBeVisible();
  starting = true;
  await rig.refresh();
  await read.click();
  await expect(page.getByRole('button', { name: 'Réessayer la même demande' })).toBeDisabled();
  await expect(read).toBeEnabled();
});

for (const refused of ['original', 'retry', 'retry before approval']) {
  test(
    'An accepted renewal outlives a late refusal of the ' + refused,
    { tag: '@flow' },
    async ({ page }) => {
      const rig = await open(
        page,
        (b) => {
          activity(b, false);
          b.desktop.advice = true;
          b.desktop.approveAdvice = true;
          b.desktop.missions[0].root = 'Navigation';
        },
        true,
      );
      const section = page.getByRole('region', { name: 'Conseil de Fleet' });
      const stored = () =>
        page.evaluate(
          () =>
            JSON.parse(localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!)!)
              .id,
        );
      await section.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
      const first = rig.holdRequest('advice');
      await section.getByRole('button', { name: 'Demander un nouveau conseil' }).click();
      await expect.poll(first.calls).toBe(1);
      const operation = await stored();
      const rows = page.getByRole('region', { name: 'Missions en cours' }).getByRole('button');
      await rows.nth(1).click();
      await rows.first().click();
      const second = rig.holdRequest('advice');
      await section.getByRole('button', { name: 'Réessayer la même demande' }).click();
      await expect.poll(second.calls).toBe(1);
      const [failure, accepted] = refused === 'original' ? [first, second] : [second, first];
      failure.release('rejected');
      if (refused !== 'original') await expect.poll(stored).toBe(rig.chat.turns[0].operation);
      if (refused !== 'original')
        await expect(section.getByRole('button', { name: 'Approuver la recommandation' })).toBeVisible();
      accepted.release({
        root: 'Navigation',
        turn: { operation, state: 'answered', reply: 'Deuxième conseil' },
      });
      await expect.poll(stored).toBe(operation);
      if (refused !== 'original') {
        await expect(section.getByRole('button', { name: 'Demander un nouveau conseil' })).toBeVisible();
        const lookup = rig.holdRequest('operation');
        const approval = rig.holdRequest('approve-advice');
        const name = refused === 'retry' ? 'Demander un nouveau conseil' : 'Approuver la recommandation';
        await section.getByRole('button', { name }).click();
        await expect.poll(lookup.calls, { timeout: 1500 }).toBe(1);
        lookup.release({
          root: 'Navigation',
          turn: { operation, state: 'answered', reply: 'Deuxième conseil' },
        });
        await expect(section.getByText('Deuxième conseil')).toBeVisible();
        expect(await stored()).toBe(operation);
        expect(approval.calls()).toBe(0);
      }
    },
  );
}

for (const original of [true, false])
  test('First advice survives refusal, original ' + original, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        activity(b, false);
        b.desktop.advice = true;
        b.desktop.approveAdvice = true;
        b.desktop.missions[0].root = 'Navigation';
      },
      true,
    );
    const section = page.getByRole('region', { name: 'Conseil de Fleet' });
    const held = rig.holdRequest('advice');
    await section.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
    await expect.poll(held.calls).toBe(1);
    const rows = page.getByRole('region', { name: 'Missions en cours' }).getByRole('button');
    await rows.nth(1).click();
    await rows.first().click();
    const second = rig.holdRequest('advice');
    await section.getByRole('button', { name: 'Réessayer la même demande' }).click();
    await expect.poll(second.calls).toBe(1);
    const contents = () =>
      page.evaluate(() =>
        localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!),
      );
    const { id: operation } = JSON.parse((await contents())!);
    if (!original) {
      second.release('rejected');
      await expect(section.getByRole('button', { name: 'Vérifier le reçu' })).toBeVisible({ timeout: 1500 });
      held.release({
        root: 'Navigation',
        turn: { operation, state: 'answered', reply: 'Premier conseil accepté' },
      });
      await expect.poll(async () => JSON.parse((await contents()) ?? '{}').id).toBe(operation);
      return;
    }
    second.release({
      root: 'Navigation',
      turn: { operation, state: 'answered', reply: 'Premier conseil accepté' },
    });
    await expect(section.getByText('Premier conseil accepté')).toBeVisible();
    held.release('rejected');
    await rig.refresh();
    expect(JSON.parse((await contents()) ?? '{}').id).toBe(operation);
  });

for (const renewal of [false, true])
  for (const inverse of renewal
    ? [false, true, 'accepted during retry', 'approval before remount']
    : [false, true]) {
    test(
      'Advice recovery after refusal, renewal ' + renewal + ' inverse ' + inverse,
      { tag: '@flow' },
      async ({ page }) => {
        const rig = await open(
          page,
          (b) => {
            activity(b, false);
            b.desktop.advice = true;
            b.desktop.approveAdvice = true;
            b.desktop.missions[0].root = 'Navigation';
          },
          true,
        );
        const section = page.getByRole('region', { name: 'Conseil de Fleet' });
        const button = (name: string) => section.getByRole('button', { name });
        const ask = button('Demander conseil à Fleet');
        const renew = button('Demander un nouveau conseil');
        if (renewal) {
          await ask.click();
          await expect(renew).toBeVisible();
        }
        const original = rig.holdRequest('advice');
        await (renewal ? renew : ask).click();
        await expect.poll(original.calls).toBe(1);
        const stored = () =>
          page.evaluate(
            () =>
              JSON.parse(
                localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!) ?? '{}',
              ).id,
          );
        const operation = await stored();
        const rows = page.getByRole('region', { name: 'Missions en cours' }).getByRole('button');
        await rows.nth(1).click();
        await rows.first().click();
        const retry = rig.holdRequest('advice');
        await button('Réessayer la même demande').click();
        await expect.poll(retry.calls).toBe(1);
        (inverse ? retry : original).release('rejected');
        if (inverse && renewal)
          await expect(
            section.getByText('Nouvelle demande refusée. Conseil précédent conservé.'),
          ).toBeVisible();
        if (inverse && renewal && inverse !== 'approval before remount') {
          const later = rig.holdRequest('advice');
          await renew.click();
          await expect.poll(later.calls).toBe(1);
          const resumed = await stored();
          if (inverse === 'accepted during retry') {
            original.release({
              root: 'Navigation',
              turn: { operation, state: 'answered', reply: 'Conseil récupéré' },
            });
            await expect
              .poll(() =>
                page.evaluate(
                  () =>
                    JSON.parse(
                      localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!)!,
                    ).attempt,
                ),
              )
              .toBeUndefined();
          }
          later.release('rejected');
          if (inverse === true) await expect(renew).toBeVisible();
          else await expect(button('Vérifier le reçu')).toBeVisible();
          if (inverse === 'accepted during retry')
            await expect(section.getByText(/Conseil précédent conservé/)).toHaveCount(0, { timeout: 1000 });
          expect(resumed).toBe(operation);
        }
        if (inverse === 'approval before remount')
          await expect(button('Approuver la recommandation')).toBeEnabled();
        rig.chat.handle({ advice: { operation, thread: 'Navigation', epoch: 'test' } });
        rig.chat.turns.at(-1)!.reply = 'Conseil récupéré';
        if (inverse !== 'accepted during retry') (inverse ? original : retry).release('timeout');
        if (!inverse || !renewal) await expect(button('Vérifier le reçu')).toBeVisible();
        if (inverse === 'approval before remount') {
          const approval = rig.holdRequest('approve-advice');
          const lookup = rig.holdRequest('operation');
          await button('Approuver la recommandation').click();
          await expect.poll(lookup.calls).toBe(1);
          lookup.release({
            root: 'Navigation',
            turn: { operation, state: 'answered', reply: 'Conseil récupéré' },
          });
          await expect(section.getByText('Conseil récupéré')).toBeVisible();
          expect(approval.calls()).toBe(0);
        }
        await rows.nth(1).click();
        await rows.first().click();
        await expect(section.getByText('Conseil récupéré')).toBeVisible({ timeout: 1500 });
        expect(await stored()).toBe(operation);
        expect(rig.chat.turns).toHaveLength(renewal ? 2 : 1);
      },
    );
  }

test(
  'A confirmation already settled by a read preserves a later renewal',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        activity(b, false);
        b.desktop.advice = true;
        b.desktop.approveAdvice = true;
        b.desktop.missions[0].root = 'Navigation';
      },
      true,
    );
    const section = page.getByRole('region', { name: 'Conseil de Fleet' });
    const button = (name: string) => section.getByRole('button', { name });
    const rows = page.getByRole('region', { name: 'Missions en cours' }).getByRole('button');
    async function reopen() {
      await rows.nth(1).click();
      await rows.first().click();
    }
    const current = () =>
      page.evaluate(
        () =>
          JSON.parse(localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!)!)
            .id,
      );
    const first = rig.holdRequest('advice');
    await button('Demander conseil à Fleet').click();
    await expect.poll(first.calls).toBe(1);
    const reply = rig.chat.handle({
      advice: { operation: await current(), thread: 'Navigation', epoch: 'test' },
    });
    await reopen();
    const renew = button('Demander un nouveau conseil');
    const next = rig.holdRequest('advice');
    await renew.click();
    await expect.poll(next.calls).toBe(1);
    const operation = await current();
    await reopen();
    const retry = rig.holdRequest('advice');
    await button('Réessayer la même demande').click();
    await expect.poll(retry.calls).toBe(1);
    retry.release('rejected');
    await expect(renew).toBeVisible();
    first.release(reply);
    rig.chat.handle({ advice: { operation, thread: 'Navigation', epoch: 'test' } });
    rig.chat.turns.at(-1)!.reply = 'Conseil le plus récent';
    next.release('timeout');
    await reopen();
    await expect(section.getByText('Conseil le plus récent')).toBeVisible({ timeout: 1500 });
    expect(await current()).toBe(operation);
  },
);
