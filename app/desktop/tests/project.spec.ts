import { expect, test, type Page } from '@playwright/test';
import { order, plain } from './factory';
import { goBack, pocket, small } from './phone';
import { here, open, toProject, visit } from './rig';
import { sheet, worker, works } from './sheet';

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
  return { ...rig, project: await toProject(page) };
}

test('A project keeps its works together and leads back to Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await expect(here(page)).toHaveText('web');
  await expect(project.locator('[data-work]')).toHaveCount(2);
  await expect(project).not.toContainText('Exporter les factures');
  await project.getByText('Navigation au clavier').click();
  await expect(project).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(project.getByRole('button', { name: /Navigation au clavier/ })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=day-projects] [data-project-link=web]')).toBeFocused();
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
  await project.getByRole('button', { name: 'Aujourd’hui' }).click();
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

test('What another window wrote in the other fields stays', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await project.getByLabel('Changer · Code').click();
  const guidance = project.getByLabel('Consignes pour l’agent');
  await guidance.fill('Utilise npm.');
  await page.evaluate(() => {
    const [key, text] = Object.entries(localStorage).find(([name]) => name.endsWith('line:web:draft'))!;
    const kept = JSON.parse(text);
    localStorage.setItem(key, JSON.stringify({ ...kept, draft: { ...kept.draft, keep: 'db' } }));
  });
  await guidance.fill('Utilise npm et Node.');
  await project.getByRole('button', { name: 'Revoir les 2 changements' }).click();
  await expect(project.getByLabel('Changements')).toContainText('db');
  await expect(project.getByLabel('Changements')).toContainText('Utilise npm et Node.');
});

test('A proposal that another window put aside says so in sight of who is under it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 560 });
  const { chat, project } = await start(page);
  await project.getByRole('button', { name: 'Aujourd’hui' }).click();
  chat.factory.lessons = [{ id: 'stall', kind: 'stall', value: null, orders: ['menu'], of: 6, add: { guidance: null, threatAlways: false, step: null, wakes: 2 } }];
  await toProject(page);
  const aside = project.getByRole('button', { name: 'Écarter' });
  await aside.scrollIntoViewIfNeeded();
  chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, dismissed: ['stall'] } };
  chat.factory.lessons = [];
  await aside.click();
  await expect(aside).toHaveCount(0);
  await expect(project.getByRole('alert')).toHaveText('Ces étapes ont changé entre-temps.');
  await expect(project.getByRole('alert')).toBeInViewport();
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
  await page.locator('[data-part=day-projects]').getByRole('button', { name: 'Analyse des traces' }).click();
  await page.getByRole('button', { name: 'Analyser maintenant' }).click();
  await expect(page.getByText('Analyse de 2 ordres en cours')).toBeVisible();
});

test('A new work that a held one asks for opens its form, from the page of its project too', { tag: '@flow' }, async ({ page }) => {
  const held = '2 open PRs come from its folder: #241 (fleet/a), #252 (fleet/b). Only #241 carries the order. Close any other on GitHub without merging it, since its merge would end the order. Its work can open again from a branch that this folder was never on';
  await works(page, [order('redirection', 'checking', now, { title: 'Corriger la redirection', project: 'portail', threadId: worker.id, who: 'owner', hold: held, action: held })]);
  const project = await toProject(page, 'portail');
  await project.getByRole('button', { name: /Corriger la redirection/ }).click();
  await sheet(page).getByRole('button', { name: 'Nouveau travail' }).click();
  await expect(page.getByRole('form', { name: 'Nouveau travail' })).toBeVisible();
  await expect(project).toHaveCount(0);
});

test('An agent that gives no sign says so on the page of its project', { tag: '@flow' }, async ({ page }) => {
  const at = new Date(Date.now() - 14 * 60_000).toISOString();
  await works(page, [order('redirection', 'building', now, { title: 'Corriger la redirection', project: 'portail', threadId: worker.id })], {
    subjects: [{ ...worker, activity: { tool: 'Bash', at, stalled: true } }],
  });
  const project = await toProject(page, 'portail');
  await expect(project.getByRole('button', { name: /Corriger la redirection/ })).toContainText('Sans activité');
});

test('Steps whose reply is lost say that someone else changed them meanwhile', { tag: '@flow' }, async ({ page }) => {
  const { project, chat } = await start(page);
  const { handle } = chat;
  chat.handle = (q) => {
    if (!q.line?.workflow) return handle(q);
    chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, keep: ['db'] } };
    return 'timeout';
  };
  await project.getByRole('button', { name: 'Changer · Arrêt' }).click();
  await page.getByRole('menuitemradio').first().click();
  await project.getByRole('button', { name: /^Revoir/ }).click();
  await project.getByRole('button', { name: /^Enregistrer/ }).click();
  await expect(project.getByRole('alert').first()).toContainText(/ont? changé/);
  await expect(project.getByRole('button', { name: 'Repartir de la version actuelle' })).toBeVisible();
  await project.getByRole('button', { name: /^Revoir/ }).click();
  await expect(project.locator('del').filter({ hasText: 'db' }), 'its draft is compared with the steps as they are now').toBeVisible();
});

test('The keys take back what was done last, then what came before', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await project.getByRole('button', { name: /Navigation au clavier/ }).click();
  const shut = page.getByRole('button', { name: /^Fermer l’onglet Navigation au clavier/ });
  await shut.click();
  await expect(shut).toHaveCount(0);
  await toProject(page, 'web');
  await project.getByRole('button', { name: 'Changer · Code' }).click();
  await project.getByRole('button', { name: 'Ajouter une étape' }).click();
  await project.getByLabel('Nom de l’étape 1').fill('journal');
  await project.getByLabel('Retirer l’étape 1').click();
  await expect(project.getByLabel('Nom de l’étape 1')).toHaveCount(0);
  await page.keyboard.press('Control+z');
  await expect(project.getByLabel('Nom de l’étape 1')).toHaveValue('journal');
  await expect(shut).toHaveCount(0);
  await project.getByRole('button', { name: 'Ajouter une étape' }).focus();
  await page.keyboard.press('Control+z');
  await expect(shut).toHaveCount(1);
});

test('A hidden step undo does not block Ctrl Z elsewhere, and a field keeps its own undo', { tag: '@flow' }, async ({ page }) => {
  const { project } = await start(page);
  await project.getByRole('button', { name: /Navigation au clavier/ }).click();
  const shut = page.getByRole('button', { name: /^Fermer l’onglet Navigation au clavier/ });
  await shut.click();
  await expect(shut).toHaveCount(0);
  await toProject(page, 'web');
  await project.getByRole('button', { name: 'Changer · Code' }).click();
  await project.getByRole('button', { name: 'Ajouter une étape' }).click();
  await project.getByLabel('Nom de l’étape 1').fill('journal');
  await project.getByLabel('Retirer l’étape 1').click();
  await expect(project.getByLabel('Nom de l’étape 1')).toHaveCount(0);
  // Inside a text field, Ctrl+Z stays with the field and does not undo the step removal.
  const guidance = project.getByLabel('Consignes pour l’agent');
  await guidance.click();
  await guidance.pressSequentially('Une règle');
  await page.keyboard.press('ControlOrMeta+z');
  await expect(guidance).not.toHaveValue('Une règle');
  await expect(project.getByLabel('Nom de l’étape 1')).toHaveCount(0);
  await expect(shut).toHaveCount(0);
  // While the project is hidden under another space, Ctrl+Z still takes back the visible closed-tab offer.
  await visit(page, 'Aujourd’hui');
  await page.keyboard.press('Control+z');
  await expect(shut).toHaveCount(1);
});
