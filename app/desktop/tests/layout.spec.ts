import { expect, test } from '@playwright/test';
import { open } from './rig';
import { personal, personalPage } from './personal';

test('Wide windows keep a readable column after switching desks', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1382 });
  await open(page, personal, true, true);
  for (const key of ['1', '2', '1', '3', 'p', '4']) {
    await page.locator(`nav [aria-keyshortcuts="${key}" i]`).click();
    const section = page.locator('[data-part=workspace] > section:not([hidden])');
    expect(await section.evaluate((e) => e.clientWidth)).toBeGreaterThan(650);
    expect(await page.locator('main').evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
  }
});

for (const actionable of [false, true])
  test(
    `A long decision remains readable in full (actionable: ${actionable})`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.setViewportSize({ width: 2560, height: 1382 });
      const text = 'Une relecture externe reste en attente. '.repeat(11).trim();
      const rig = await open(
        page,
        (board) => {
          board.needsYou.questions.items = [{ ...board.needsYou.questions.items[0], text, actionable }];
        },
        true,
        true,
      );
      if (actionable) {
        rig.chat.decisions.item.text = text;
        await page.reload();
        await expect(page.locator('[data-part=inline-decision]')).toBeVisible();
      }
      const title = page.getByRole('heading', { level: 1 }).first();
      await expect(title).toHaveText(text);
      expect(await title.evaluate((e) => e.scrollHeight <= e.clientHeight + 1)).toBe(true);
      expect(await title.evaluate((e) => parseFloat(getComputedStyle(e).fontSize))).toBeLessThanOrEqual(26);
    },
  );

test(
  'PR descriptions render headings and tables without loading external content',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, personal, true);
    const request = rig.holdRequest('personal');
    await page.keyboard.press('p');
    await expect.poll(request.calls).toBe(1);
    const reply = personalPage({ head: 'a'.repeat(40) }, Date.now());
    if (!('detail' in reply)) throw new Error('Missing PR fixture');
    reply.detail.body =
      '## What\n\n| File | Change |\n| --- | --- |\n| `api.ts` | Fix |\n\n> first\n> second\n\nfoo\\_bar\n\n<details>\nexample\n</details>\n\n![image](https://example.org/a)\n\n<img src="/external">';
    request.release(reply);
    const panel = page.getByRole('region', { name: 'Détail GitHub' });
    await expect(panel.getByRole('heading', { name: 'What' })).toBeVisible();
    await expect(panel.getByRole('cell', { name: 'api.ts' })).toBeVisible();
    await expect(panel.locator('blockquote')).toHaveText('first second');
    await expect(panel.getByText('foo_bar')).toBeVisible();
    await expect(panel.getByText('<details> example </details>')).toHaveCSS('white-space', 'pre-wrap');
    await expect(panel.locator('img,iframe,script,details')).toHaveCount(0);
  },
);
