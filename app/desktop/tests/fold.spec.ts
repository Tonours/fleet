import { expect, test } from '@playwright/test';
import { open, seedMessages } from './rig';

/** Snapshots that move forward, so an open conversation is read again. */
function clock() {
  let tick = 0;
  return (b: { at: string; needsYou: { questions: { items: unknown[] } } }) => {
    b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
    b.needsYou.questions.items = [];
  };
}

test('every exchange stays open, however old it is', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 5);
  await rig.refresh();
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(5);
  for (const n of [0, 4]) {
    await expect(turns.nth(n).getByText('Tour ' + n, { exact: true })).toBeVisible();
    await expect(turns.nth(n).getByText('MCP attend ton avis.')).toBeVisible();
  }
  await expect(turns.locator('details')).toHaveCount(0);

  seedMessages(rig.chat, 6);
  await rig.refresh();
  await expect(turns).toHaveCount(6);
  await expect(turns.first().getByText('MCP attend ton avis.')).toBeVisible();
  await expect(turns.last()).toContainText('Tour 5');
});

test('an old turn without an answer says so in its place', { tag: '@component' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 4);
  Object.assign(rig.chat.turns[0], { state: 'interrupted', reply: null });
  await rig.refresh();
  const first = page.locator('[data-part=message]').first();
  await expect(first).toContainText('Tour 0');
  await expect(first).toContainText('Réponse interrompue au redémarrage.');
});

test('A reply that failed, or was cut, still tells what the Chief had done', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 3);
  const steps = [{ id: 'topo', kind: 'tool', title: '$ fleet topo', detail: '3 threads actifs', status: 'done' }];
  Object.assign(rig.chat.turns[0], { state: 'interrupted', reply: null, steps });
  Object.assign(rig.chat.turns[1], { state: 'failed', reply: null, steps });
  await rig.refresh();
  const turns = page.locator('[data-part=message]');
  for (const [n, said] of ['Réponse interrompue au redémarrage.', 'Le Chief n’a pas pu répondre.'].entries()) {
    await expect(turns.nth(n)).toContainText(said);
    await turns.nth(n).locator('summary', { hasText: 'Étapes' }).click();
    await expect(turns.nth(n).locator('[data-part=turn-steps]')).toContainText('$ fleet topo');
  }
});
