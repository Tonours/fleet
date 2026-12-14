import { expect, test, type Page } from '@playwright/test';
import { open } from './rig';

const block = (page: Page) => page.locator('[data-part=return]');
const lu = (page: Page) => block(page).getByRole('button', { name: 'Lu', exact: true });
const read = (page: Page) => block(page).getByText('Marqué comme lu');

/** Open Fleet with return recap, holding mark acknowledgements until `confirm`. */
async function start(page: Page) {
  const rig = await open(page, undefined, true);
  await expect(block(page)).toBeVisible();
  const marks: unknown[] = [];
  let confirm!: () => void;
  const gate = new Promise<void>((done) => (confirm = done));
  const original = rig.chat.handle;
  rig.chat.handle = ((q: Parameters<typeof original>[0]) => {
    if (!q.read?.mark) return original(q);
    marks.push(q.read);
    return gate.then(() => (rig.options.failPage ? 'timeout' : original(q)));
  }) as unknown as typeof original;
  return { ...rig, marks, confirm };
}

test('AC-3 · return recap starts collapsed and is acknowledged only on explicit Lu click', { tag: '@flow' }, async ({ page }) => {
  const { marks, confirm, chat } = await start(page);
  // Collapsed by default inside Fleet home.
  await expect(block(page).locator('details')).not.toHaveAttribute('open', '');
  await expect(block(page)).toContainText('Depuis ton retour');

  // Typing in Chief chat and scrolling never silently acknowledges the return recap.
  const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
  await composer.fill('Point rapide');
  await page.mouse.move(450, 400);
  await page.mouse.wheel(0, 200);
  await page.waitForTimeout(150);
  expect(marks).toHaveLength(0);
  expect(chat.reads.get('feed')).toBe(1153);

  // Expanding reveals the summary details.
  await block(page).locator('summary').click();
  await expect(block(page).locator('details')).toHaveAttribute('open', '');
  expect(marks).toHaveLength(0);

  // Explicit click on `Lu` marks wire space `feed` as read.
  await lu(page).click();
  await expect.poll(() => marks.length).toBe(1);
  expect(marks[0]).toMatchObject({ space: 'feed', mark: true });
  confirm();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(chat.reads.get('feed')).toBe(1200);
});

test('AC-3 · a failed acknowledgement leaves Lu recoverable, and leaving clears the read banner', { tag: '@flow' }, async ({ page }) => {
  const { marks, confirm, chat, options } = await start(page);
  options.failPage = true;
  confirm();
  await lu(page).click();
  const error = page.locator('[data-part=return-error]');
  await expect(error).toContainText('Reprise à vérifier');
  await expect(page.getByRole('button', { name: 'Lu', exact: true })).toHaveCount(0);
  expect(chat.reads.get('feed')).toBe(1153);

  options.failPage = false;
  await error.getByRole('button', { name: 'Recharger' }).click();
  await expect(lu(page)).toBeVisible();
  await lu(page).click();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(marks).toHaveLength(2);

  // Leaving Fleet and coming back removes the already-read summary.
  await page.keyboard.press('p');
  await page.keyboard.press('1');
  await expect(block(page)).toHaveCount(0);
});

test('AC-3 · a late refusal removes the recap without acknowledging', { tag: '@flow' }, async ({ page }) => {
  const { confirm, chat, marks } = await start(page);
  await lu(page).click();
  await expect.poll(() => marks.length).toBe(1);
  chat.state.refuse = true;
  confirm();
  await expect(page.locator('[data-part=return], [data-part=return-error]')).toHaveCount(0);
  expect(chat.reads.get('feed')).toBe(1153);
});

test('G6 · Lu and Marqué comme lu share one cell without shifting height', { tag: '@flow' }, async ({ page }) => {
  const { confirm } = await start(page);
  const measure = () =>
    block(page).evaluate((el) => {
      const [before, after] = [...el.querySelector('[data-action=read]')!.parentElement!.children].map((x) =>
        x.getBoundingClientRect(),
      );
      return {
        shared:
          Math.abs(before.right - after.right) <= 1 &&
          Math.abs(before.top + before.bottom - after.top - after.bottom) <= 2,
        height: el.getBoundingClientRect().height,
      };
    });
  const before = await measure();
  expect(before.shared).toBe(true);
  await lu(page).click();
  confirm();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  const after = await measure();
  expect(Math.abs(after.height - before.height)).toBeLessThanOrEqual(1);
});
