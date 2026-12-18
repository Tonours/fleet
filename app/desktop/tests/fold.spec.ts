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

test('only the last three exchanges stay open and earlier ones fold to one line', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 5);
  await rig.refresh();
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(5);
  const folded = page.locator('[data-part=message][data-folded]');
  await expect(folded).toHaveCount(2);
  await expect(turns.nth(2)).not.toHaveAttribute('data-folded');

  const first = folded.first().locator('[data-part=turn-fold]');
  await expect(first).toContainText('Tour 0');
  await expect(first).toContainText('MCP attend ton avis.');
  const row = await folded.first().locator('summary').boundingBox();
  expect(row!.height).toBeLessThan(40);
  await expect(folded.first().locator('details')).not.toHaveAttribute('open');

  await first.click();
  await expect(folded.first().locator('details')).toHaveAttribute('open');
  await expect(folded.first().getByText('Tour 0', { exact: true }).last()).toBeVisible();

  seedMessages(rig.chat, 6);
  await rig.refresh();
  await expect(turns).toHaveCount(6);
  await expect(folded).toHaveCount(3);
  await expect(turns.last()).toContainText('Tour 5');
  await expect(turns.last()).not.toHaveAttribute('data-folded');
});

test('a folded turn without an answer says so on its line', { tag: '@component' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 4);
  Object.assign(rig.chat.turns[0], { state: 'interrupted', reply: null });
  await rig.refresh();
  const line = page.locator('[data-part=message][data-folded] [data-part=turn-fold]');
  await expect(line).toHaveCount(1);
  await expect(line).toContainText('Tour 0');
  await expect(line).toContainText('Réponse interrompue au redémarrage.');
});
