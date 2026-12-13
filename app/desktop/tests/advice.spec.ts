import { test, expect } from '@playwright/test';
import { open, filled } from './rig';
import { activity } from './activity';

test('Advice survives a lost approval reply without sending twice', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(
    page,
    (b) => {
      activity(b, false);
      b.desktop.advice = true;
      b.desktop.missions[0].root = 'Navigation';
    },
    true,
  );
  const ask = rig.holdRequest('advice');
  await page.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
  await expect.poll(ask.calls).toBe(1);
  const id = await page.evaluate(() =>
    localStorage.getItem(Object.keys(localStorage).find((k) => k.includes(':advice:'))!),
  );
  expect(id).toBeTruthy();
  const reply = {
    mission: 'a',
    turn: { operation: id, state: 'answered', reply: 'Le raccourci échoue.' },
    proposal: {
      revision: 'rev',
      instruction: 'Isoler le test.',
      effect: 'Identifier la cause.',
      targets: ['Navigation', 'Tests'],
    },
  };
  ask.release(reply);
  await expect(page.getByText('Le raccourci échoue.')).toBeVisible();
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
    await expect(page.getByRole('region', { name: 'Avec Fleet' }).getByText('La flèche haut ferme le menu.', { exact: true })).toBeVisible();
  },
);
