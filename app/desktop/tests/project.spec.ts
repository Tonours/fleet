import { expect, test, type Page } from '@playwright/test';
import { order, plain } from './factory';
import { goBack, pocket, small } from './phone';
import { here, open, toProject, visit } from './rig';

const now = Date.parse('2026-12-15T10:00:00Z');

async function start(page: Page) {
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web', 'api'],
        orders: [
          order('clavier', 'building', now, { title: 'Navigation au clavier' }),
          order('export', 'checking', now, { title: 'Exporter les factures', project: 'api' }),
          order('menu', 'delivered', now, { title: 'Garder le menu ouvert' }),
        ],
      });
    },
  });
  await visit(page, 'Usine');
  return { ...rig, project: await toProject(page) };
}

test('A project keeps its works together and leads back to Usine', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await expect(here(page)).toHaveText('web');
  await expect(project.locator('[data-work]')).toHaveCount(2);
  await expect(project).not.toContainText('Exporter les factures');
  await project.getByText('Navigation au clavier').click();
  await expect(project).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(project.getByRole('button', { name: /Navigation au clavier/ })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('button', { name: /^Projets/ })).toBeFocused();
});

test('The middle rule alone is tinted, and a paste of 5000 lines can be taken back', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await project.getByRole('button', { name: 'Changer · Code' }).click();
  const field = project.getByLabel('Consignes pour l’agent');
  const review = project.getByRole('button', { name: /^Revoir/ });
  await field.fill('un\n' + 'a'.repeat(301) + '\ntrois');
  await expect(field).toHaveAttribute('data-past', '303');
  await expect(field).toHaveAttribute('data-until', '304');
  await expect.poll(() => field.evaluate((el) => getComputedStyle(el).getPropertyValue('--excess'))).toContain('gradient');
  await expect(review).toBeDisabled();
  await field.evaluate((box: HTMLTextAreaElement) => {
    const data = Array.from({ length: 5000 }, (_, i) => String(i)).join('\n');
    box.setRangeText(data, 0, box.textLength, 'end');
    box.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste', data }));
  });
  await expect(project.getByText(/4990 consignes de trop/)).toBeVisible();
  await field.fill('Une ligne');
  await expect.poll(() => review.isEnabled()).toBe(true);
  await field.press('Control+Enter');
  await expect(project.getByLabel('Changements')).toContainText('Une ligne');
  await expect(project.getByRole('button', { name: /Enregistrer/ })).toBeEnabled();
});

test('Removing a step and undoing it preserves its neighbours and their edits', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await project.getByRole('button', { name: 'Changer · Code' }).click();
  for (const [i, name] of ['journal', 'guide'].entries()) {
    await project.getByRole('button', { name: 'Ajouter une étape' }).click();
    await project.getByLabel('Nom de l’étape ' + (i + 1)).fill(name);
  }
  await project.getByLabel('Retirer l’étape 1').click();
  await expect(project.getByLabel('Nom de l’étape 1')).toHaveValue('guide');
  await project.getByLabel('Nom de l’étape 1').fill('manuel');
  await project.getByRole('button', { name: 'Annuler', exact: true }).click();
  await expect(project.getByLabel('Nom de l’étape 1')).toBeFocused();
  await expect(project.getByLabel('Nom de l’étape 1')).toHaveValue('journal');
  await expect(project.getByLabel('Nom de l’étape 2')).toHaveValue('manuel');
  await project.getByLabel('Retirer l’étape 2').click();
  await page.keyboard.press('Control+z');
  await expect(project.getByLabel('Nom de l’étape 2')).toHaveValue('manuel');
});

test('A lost reply is confirmed by reading the saved steps once', { tag: '@flow' }, async ({ page }) => {
  const { project, chat } = await start(page);
  const { handle } = chat;
  chat.handle = (q) => (q.line?.workflow ? (handle(q), 'timeout') : handle(q));
  await project.getByRole('button', { name: 'Changer · Arrêt' }).click();
  await page.getByRole('menuitemradio').first().click();
  await project.getByRole('button', { name: /^Revoir/ }).click();
  await project.getByRole('button', { name: /^Enregistrer/ }).click();
  await expect(project.getByText(/^Enregistré/)).toBeVisible();
  await expect.poll(() => chat.factory.asked.filter((q) => q.workflow).map((q) => q.workflow)).toEqual([{ ...plain, wakes: 1 }]);
});

test('A step fades where it was and the next one slides into place', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await project.getByLabel('Changer · Code').click();
  for (const [at, name] of ['journal', 'guide'].entries()) {
    await project.getByRole('button', { name: 'Ajouter une étape' }).click();
    await project.getByLabel('Nom de l’étape ' + (at + 1)).fill(name);
  }
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await project.evaluate((el) => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) {
      const motion = animate.apply(this, args);
      if (el.contains(this) && this.closest('fieldset')) motion.pause();
      return motion;
    };
  });
  await project.getByLabel('Retirer l’étape 1').click();
  await expect
    .poll(() =>
      project.locator('fieldset').evaluate((el) =>
        el
          .getAnimations({ subtree: true })
          .flatMap(({ effect }) => {
            if (!(effect instanceof KeyframeEffect)) return [];
            if (!(effect.target instanceof HTMLElement) || !effect.target.matches('[data-step], [inert]')) return [];
            const [from, to] = effect.getKeyframes();
            if (to.opacity === '0') return ['fade'];
            return from.translate && to.translate && from.translate !== to.translate ? ['slide'] : [];
          })
          .sort(),
      ),
    )
    .toEqual(['fade', 'slide']);
});

test.describe('A project on the phone', () => {
  test.use(small);
  test('Back leaves the project and its draft stays', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { project } = await start(page);
    await project.getByLabel('Changer · Code').tap();
    await project.getByLabel('Consignes pour l’agent').fill('Ne touche pas au schéma.');
    await goBack(page);
    await expect(project).toBeHidden();
    await toProject(page);
    await expect(project.getByText('Consigne : Ne touche pas au schéma.')).toBeVisible();
  });
});

test('Dismissing a lesson never rebases a draft over unseen edits', { tag: '@flow' }, async ({ page }) => {
  const { chat, project } = await start(page);
  await project.getByLabel('Changer · Code').click();
  await project.getByLabel('Consignes pour l’agent').fill('Utilise npm.');
  await project.getByRole('button', { name: 'Usine' }).click();
  chat.factory.lines.web = { revision: 'r2', workflow: { ...plain, keep: ['db'] } };
  chat.factory.lessons = [
    {
      id: 'check:lint',
      kind: 'check',
      value: 'lint',
      orders: ['export', 'menu'],
      of: 6,
      add: { guidance: 'Vérifie le style.', threatAlways: false, step: null, wakes: null },
    },
  ];
  await toProject(page);
  await project.getByRole('button', { name: 'Écarter' }).click();
  await expect(project.getByText(/^Proposition écartée/)).toBeVisible();
  await expect(project.getByRole('alert')).toContainText('ont changé depuis ton brouillon');
  await expect.poll(() => chat.factory.lines.web.workflow).toEqual({ ...plain, keep: ['db'], dismissed: ['check:lint'] });
  await project.getByRole('button', { name: 'Revoir les 2 changements' }).click();
  await expect(project.locator('del').filter({ hasText: 'db' })).toBeVisible();
  await expect(project.getByLabel('Changements')).toContainText('Utilise npm.');
});

test('A second change to the same setting is shown before review', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  for (const index of [0, 1]) {
    await project.getByLabel('Changer · Arrêt').click();
    const choice = page.getByRole('menuitemradio').nth(index);
    const words = await choice.innerText();
    await choice.click();
    await expect(project.getByRole('list', { name: 'Étapes' })).toContainText(words);
  }
});

test('A pending save keeps the comparison and takes only one press', { tag: '@flow' }, async ({ page }) => {
  const { project, holdRequest, chat } = await start(page);
  await project.getByLabel('Changer · Arrêt').click();
  await page.getByRole('menuitemradio').first().click();
  await project.getByRole('button', { name: /^Revoir/ }).click();
  const held = holdRequest('line');
  await project.getByRole('button', { name: /^Enregistrer/ }).click();
  await expect.poll(held.calls).toBe(1);
  await page.keyboard.press('Escape');
  await expect(project.getByLabel('Changements')).toBeVisible();
  await page.keyboard.press('Control+Enter');
  held.release(chat.factory.line({ project: 'web', workflow: { ...plain, wakes: 1 } }));
  await expect(project.getByText(/^Enregistré/)).toBeVisible();
  await expect.poll(held.calls).toBe(1);
});

test('Review shows when a project repeats a name already reserved by Fleet', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await project.getByLabel('Changer · Réservé').click();
  await project.getByLabel('Fichiers et dossiers réservés').fill('scripts');
  await project.getByRole('button', { name: /^Revoir/ }).click();
  await expect(project.getByLabel('Changements')).toContainText('.github, scripts');
  await expect(project.getByLabel('Changements')).toContainText('Par le projet : scripts');
});

test('A study can still be started when the last project has left', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: [], orders: [], study: { every: 10, unread: 2, last: null, improvements: [] } });
    },
  });
  await visit(page, 'Usine');
  await page.getByRole('button', { name: 'Analyser maintenant' }).click();
  await expect(page.getByText('Analyse de 2 ordres en cours')).toBeVisible();
});
