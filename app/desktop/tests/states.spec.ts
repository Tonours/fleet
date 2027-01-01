import { expect, test, type Page } from '@playwright/test';
import { writeFile } from 'node:fs/promises';
import { open, pressTool, source, stopped } from './rig';
import { personal } from './personal';

// Exercise the real controls and IPC fixtures. The optional gallery never ships with Fleet.
const states = {
  idle: 'Décision en attente',
  hover: 'Survol d’une option',
  pressed: 'Bouton de souris enfoncé',
  selected: 'Choix sélectionné',
  focus: 'Navigation au clavier',
  list: 'Tout ce qui attend',
  disabled: 'Brouillon modifiable, envoi désactivé',
  busy: 'Actualisation en cours',
  error: 'Hors connexion',
  empty: 'Recherche sans résultat',
  detail: 'Dépôt au nom long et détail de PR',
};
type State = keyof typeof states;

async function visit(page: Page, save: (state: State) => Promise<void>) {
  const now = Date.parse('2026-12-14T09:30:00Z');
  await page.clock.install({ time: now - 60_000 });
  await page.clock.pauseAt(now);
  const repo = 'atelier-de-synchronisation-et-de-gestion-des-acces/' + 'synchronisation'.repeat(6);
  const rig = await open(page, (board) => {
    personal(board);
    board.prs!.groups![0].items[1].repo = repo;
    board.prs!.groups![0].items[1].head = 'b'.repeat(40);
  }, true, true, { now, eligible: false });
  const card = page.locator('[data-part=ask-decision]');
  const choices = card.getByRole('radio');
  const next = card.getByRole('button', { name: 'Continuer' });
  await expect(next).toBeDisabled();
  await expect(card).toContainText('Le menu reste plus court');
  await page.evaluate(() => document.fonts.ready);
  const box = await next.boundingBox();
  await save('idle');
  await choices.first().hover();
  await save('hover');
  const option = card.locator('[data-part=option]').first();
  const background = () =>
    option.evaluate((el) => {
      const { backgroundColor, backgroundImage } = getComputedStyle(el);
      return `${backgroundColor} ${backgroundImage}`;
    });
  const hoverBackground = await background();
  await page.mouse.down();
  expect(await background()).not.toBe(hoverBackground);
  await expect(choices.first()).not.toBeChecked();
  await save('pressed');
  await page.mouse.up();
  await expect(choices.first()).toBeChecked();
  await expect(next).toBeEnabled();
  await save('selected');
  await page.mouse.move(0, 0);
  await choices.first().press('ArrowDown');
  await expect(choices.nth(1)).toBeFocused();
  await expect(choices.nth(1)).toBeChecked();
  await save('focus');
  expect(await next.boundingBox()).toEqual(box);

  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Tous les sujets');
  await page.keyboard.press('Enter');
  const list = page.getByRole('complementary', { name: 'Tous les sujets' });
  await expect(list).toBeVisible();
  await save('list');
  await page.keyboard.press('Escape');
  await expect(list).toHaveCount(0);

  await page.getByRole('main').focus();
  await page.keyboard.press('/');
  const input = page.getByRole('textbox', { name: 'Message au Chief' });
  await expect(input).toBeFocused();
  const draft = 'Vérifie les droits d’export.\nPréviens-moi quand le correctif est prêt.';
  await input.fill(draft);
  await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
  await expect(stopped(page)).toBeInViewport();
  await save('disabled');
  const sourceBox = await source(page).boundingBox();
  const held = rig.holdRequest('snapshot');
  await pressTool(page, /^Lire à nouveau/);
  await expect.poll(held.waiting).toBe(true);
  await expect(page.getByRole('main')).toHaveAttribute('aria-busy', 'true');
  expect(await source(page).boundingBox()).toEqual(sourceBox);
  await save('busy');
  held.release('offline');
  await expect(stopped(page)).toContainText('Hors connexion depuis');
  await save('error');
  await pressTool(page, /^Lire à nouveau/);
  await expect(stopped(page)).not.toContainText('Hors connexion');
  await expect(input).toHaveValue(draft);
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('dossier introuvable');
  await expect(page.getByRole('dialog').getByRole('status')).toContainText('Aucun résultat');
  await save('empty');
  await page.keyboard.press('Escape');
  await page.clock.runFor(100);
  await page.getByRole('main').focus();
  await page.keyboard.press('p');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(page.getByRole('region', { name: 'Détail GitHub' }).getByText('Les droits suivent le rôle.')).toBeVisible();
  await save('detail');
  await page.getByRole('region', { name: 'Détail GitHub' }).locator('[data-part=up]').click();
  const longName = page.locator('[data-part=personal-desk]').getByRole('button', { name: /Navigation mobile/ });
  await expect(longName).toContainText(repo);
  await page.evaluate(() => { document.documentElement.style.fontSize = '24px'; });
  await longName.press('Enter');
  const detail = page.getByRole('region', { name: 'Détail GitHub' });
  const fullRepo = detail.getByText(repo, { exact: true });
  await expect(fullRepo).toBeVisible();
  for (const width of [1280, 1024, 900]) {
    await page.setViewportSize({ width, height: 820 });
    await page.clock.runFor(64);
    const title = await detail.getByText('Navigation mobile', { exact: true }).boundingBox();
    const label = await fullRepo.boundingBox();
    const toolbar = await fullRepo.locator('../..').boundingBox();
    const read = await detail.getByRole('button', { name: /Lire sur GitHub|Actualiser le détail/ }).boundingBox();
    expect(read!.y + read!.height, 'refresh stays above title at ' + width).toBeLessThanOrEqual(title!.y);
    expect(label!.y, 'repository stays in its header at ' + width).toBeGreaterThanOrEqual(toolbar!.y);
    expect(label!.y + label!.height, 'repository above PR title at ' + width).toBeLessThanOrEqual(title!.y);
  }
  expect(rig.chat.decisions.calls).toHaveLength(0);
  expect(rig.chat.state.dispatches).toBe(0);
}

test('Shared controls keep their position and preserve drafts across states', { tag: '@component' }, async ({ browser }, info) => {
  const frames = new Map<State, string[]>();
  for (const colorScheme of ['light', 'dark'] as const) {
    const page = await browser.newPage({ colorScheme, viewport: { width: 1280, height: 820 }, locale: 'fr-FR' });
    try {
      await visit(page, async (state) => {
        await page.clock.runFor(64);
        const overflow = await page.evaluate(() => {
          const main = document.querySelector('main')!;
          return Math.max(main.scrollWidth - main.clientWidth, document.documentElement.scrollWidth - innerWidth);
        });
        expect(overflow, state).toBeLessThanOrEqual(1);
        if (!process.env.FLEET_STATE_GALLERY) return;
        const png = await page.screenshot({ animations: 'disabled', caret: 'hide' });
        frames.set(state, [...(frames.get(state) ?? []), png.toString('base64')]);
      });
    } finally {
      await page.close();
    }
  }
  if (!frames.size) return;
  expect([...frames.keys()]).toEqual(Object.keys(states));
  const html = `<!doctype html><html lang="fr"><meta charset="utf-8"><title>Fleet · États des composants</title>
  <style>body{font:15px system-ui;margin:2vw;background:#f5f6f8;color:#212328}h1{font-size:24px}h2{font-size:16px;margin:2rem 0 .75rem}div{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(520px,100%),1fr));gap:1rem}img{width:100%;border-radius:10px}</style>
  <h1>Fleet · États des composants</h1><p>Données de démonstration · 1 280 × 820 px · Thèmes clair et sombre</p>
  ${[...frames].map(([key, images]) => `<h2>${states[key]}</h2><div>${images.map((image, i) =>
    `<img loading="lazy" alt="${states[key]}, thème ${i ? 'sombre' : 'clair'}" src="data:image/png;base64,${image}">`).join('')}</div>`).join('')}`;
  await writeFile(info.outputPath('etats.html'), html);
});
