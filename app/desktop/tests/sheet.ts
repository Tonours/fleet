import { expect, type Page } from '@playwright/test';
import type { Expectation, FullOrder, OrderPhase, Piece } from '../src/factory';
import { day, now, type Subject } from './beside';
import { blocks, evidence, only, order, unread } from './factory';
import { changed, pulls } from './pull';
import { toProject, visit } from './rig';

const minute = 60_000;
const head = '1'.repeat(40);
export const pr = { number: 241, url: 'https://github.com/atelier/portail/pull/241', weakened: [] as string[], head };
/** Who works on the order, in the thread of its PR. */
export const worker: Subject = {
  id: 't0', agent: 'Iris', project: 'portail', slug: 'corriger-la-redirection', pane: { agent: 'Iris', state: 'working', harness: 'Claude' },
  said: 'Les trois corrections sont faites.\n\nJ’ai gardé les filtres dans l’adresse de la page : un lien partagé montre la même liste.', saidAgo: 2,
};
/** The same once it has nothing left to give. */
const rested: Subject = { ...worker, pane: { ...worker.pane!, state: 'idle' } };
const expects = (one: Expectation['state'], other: Expectation['state']): Expectation[] => [
  { name: 'expected', text: 'On revient à la page demandée.', state: one, place: one === 'shown' ? 'tests/login.spec.ts:18' : null },
  { name: 'mustNotChange', text: 'L’accueil reste la page de qui se connecte sans rien demander.', state: other, place: null },
];
export const passed = (...names: string[]) => names.map((name) => ({ name, state: 'passed' as const }));
const missing = (...names: string[]): Record<string, Omit<Piece, 'name'>> => Object.fromEntries(names.map((name) => [name, { state: 'missing' }]));
const one = (phase: OrderPhase, own: Partial<FullOrder>) =>
  order('redirection', phase, now, { title: 'Corriger la redirection après la connexion', project: 'portail', threadId: worker.id, createdAt: now - 26 * 60 * minute, ...own });
const logic: FullOrder['reviews'][number] = {
  axis: 'logic', round: 1, head, notReviewed: [], omitted: 0,
  findings: [{ severity: 'medium', text: 'La fin de l’adresse, après le #, se perd : on revient en haut de la page.' }],
  questions: [{ severity: 'low', text: 'Une adresse sans page demandée mène-t-elle bien à l’accueil ?' }],
};

/** Fleet starts its agent: nothing of it is written. */
export const starting = (own: Partial<FullOrder> = {}) =>
  one('planning', {
    who: 'fleet', action: 'starts its agent', thread: 'starting', createdAt: now, movedAt: now, tally: { ...one('planning', {}).tally, versions: 0, plans: 0 }, facts: [],
    evidence: evidence(missing('plan.ready', 'checks.local', 'checks.required', 'review.logic', 'review.spec', 'review.threat', 'review.attack_tests', 'plan.archived')), ...own,
  });
/** Its agent is there, and writes the plan. */
export const planning = (own: Partial<FullOrder> = {}) => starting({ who: 'agent', action: 'its agent writes the plan', thread: 'working', ...own });
/** GitHub checks its version. */
export const checking = (own: Partial<FullOrder> = {}) =>
  one('checking', {
    who: 'github', action: 'checks.required: tests runs', pr: { ...pr, checks: [...passed('build', 'types'), { name: 'tests', state: 'running' }] },
    evidence: evidence({ ...missing('review.logic', 'review.threat', 'review.attack_tests'), 'checks.required': { state: 'waiting', why: 'tests runs' } }),
    expectations: expects('unchecked', 'unchecked'), ...own,
  });
/** Another agent reads it. */
export const reviewing = (own: Partial<FullOrder> = {}) =>
  one('reviewing', {
    who: 'fleet', action: 'review.logic: round 1 runs', pr: { ...pr, checks: passed('build', 'types', 'tests') },
    evidence: evidence({ 'review.logic': { state: 'waiting', why: 'round 1 runs' } }), expectations: expects('unchecked', 'unchecked'), ...own,
  });
/** Its agent mends the version that a review sent back. */
export const mending = (own: Partial<FullOrder> = {}) =>
  one('reviewing', {
    who: 'agent', action: `review.logic: ${blocks('logic', 1).why}`, pr: { ...pr, checks: passed('build', 'types', 'tests') }, evidence: evidence({ 'review.logic': blocks('logic', 1) }),
    expectations: expects('shown', 'unchecked'), reviews: [{ ...logic, findings: [{ severity: 'high', text: 'Une adresse d’un autre site est suivie après la connexion.' }] }], ...own,
  });
/** All is given but its merge. */
export const ready = (own: Partial<FullOrder> = {}) =>
  one('ready', {
    who: 'owner', action: `merge ${pr.url} on GitHub`, pr: { ...pr, checks: passed('build', 'types', 'tests') }, remarks: 2, expectations: expects('shown', 'shown'),
    reviews: [logic], tally: { ...one('ready', {}).tally, logic: 1, threat: 1 }, acts: ['suspend'], cost: { total: 2_340_000, steps: { planning: 210_000, building: 1_400_000, checking: 90_000, reviewing: 640_000 }, whole: false }, ...own,
  });
/** Fleet was started again, and reads its PR once more. */
export const rereading = (own: Partial<FullOrder> = {}) =>
  ready({ who: 'fleet', action: 'reads the PR again after its start', stale: true, evidence: unread(), expectations: expects('unchecked', 'unchecked'), ...own });
/** It was merged before its review was given. */
export const merged = (own: Partial<FullOrder> = {}) =>
  one('delivered', {
    pr: { ...pr, checks: passed('build', 'types', 'tests') }, evidence: evidence({ 'review.logic': { state: 'waiting', why: 'round 1 starts once the required checks pass' } }),
    missingAtMerge: ['review.logic'], expectations: expects('unchecked', 'unchecked'), ...own,
  });
const settle = '1 blocking objection that only its agent answered: `fleet order retry redirection` has the change checked again, or merge its PR on GitHub as it is';
/** Only its agent answered what its review objects to. */
export const contested = (own: Partial<FullOrder> = {}) =>
  one('reviewing', {
    who: 'owner', hold: settle, action: settle, pr: { ...pr, checks: passed('build', 'types', 'tests') }, evidence: evidence({ 'review.logic': only('logic') }),
    expectations: expects('shown', 'unchecked'), tally: { ...one('reviewing', {}).tally, logic: 2, threat: 1 }, answer: 'La connexion ne rend jamais cette page : l’adresse est vérifiée avant.',
    reviews: [{ ...logic, round: 2, findings: [{ severity: 'high', text: 'Une adresse d’un autre site est suivie après la connexion.' }], questions: [] }], ...own,
  });
/** The same once its agent handed its second version. */
export const second = (one: FullOrder): FullOrder => ({ ...one, movedAt: now + 1, pr: { ...one.pr!, head: '2'.repeat(40) }, tally: { ...one.tally, versions: 2 } });

/** The app with these orders and the agent of the first one, whose PR changes three files. Each of them shows once the daemon tells of it. */
export async function works(page: Page, orders: FullOrder[], more: Omit<Parameters<typeof pulls>[0] & {}, 'subjects'> & { subjects?: Subject[] } = {}) {
  const { prepare, adjust, ...own } = more;
  const given = pulls({
    subjects: [{ ...(['ready', 'delivered'].includes(orders[0]?.phase) ? rested : worker) }], ...own,
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders });
      prepare?.(chat);
    },
  }, worker.id);
  const read = given.adjust;
  given.adjust = (board) => {
    read(board);
    adjust?.(board);
  };
  given.first.files = [changed('src/auth/afterLogin.ts', {}, 'login'), changed('tests/login.spec.ts', {}, 'test'), changed('src/routes.ts')];
  return { ...(await day(page, given)), pull: given.first, github: given.state };
}
/** The line of an order on a project page or finished list. */
export const lineOf = (page: Page, id: string) =>
  page
    .locator(
      [
        `[data-part=day] [data-order-id="${id}"] [data-item]`,
        `[data-part=lead][data-lead-order="${id}"] > div > button:first-child`,
        `[data-part=project]:visible [data-work="${id}"] [data-item]`,
        `[data-part=finished] [data-finished-order="${id}"] [data-item]`,
        `[data-part=outage] [data-work="order:${id}"] [data-item]`,
      ].join(', '),
    )
    .first();
/** The order that is read, over the whole page. */
export const sheet = (page: Page) => page.getByRole('region', { name: 'Ordre', exact: true });
export const title = (page: Page) => sheet(page).getByRole('heading', { level: 1 });
export const steps = (page: Page) => sheet(page).getByRole('navigation', { name: 'Dans ce travail' }).getByRole('button');
export const step = (page: Page, name: string) => steps(page).filter({ hasText: name });
/** The steps as they are named, with their state. */
export const stepsAre = (page: Page) => expect.poll(() => steps(page).evaluateAll((all) => all.map((one) => one.ariaLabel)));
/** A part of the sheet, by its title. */
export const part = (page: Page, name: string) => sheet(page).getByRole('region', { name, exact: true });
/** Who works on it, with their field and what is left to its owner. */
export const agent = (page: Page) => sheet(page).getByRole('complementary', { name: 'Son agent' });
/** What is left to its owner. */
export const act = (page: Page) => sheet(page).locator('[data-part=act]');
const back = (page: Page) => sheet(page).locator('[data-part=up]');
/** Back to the page that led there. */
export const up = (page: Page) => back(page).click();
/** Reads the order of this name, from a project page or from Aujourd’hui. */
export async function look(page: Page, name: string | RegExp) {
  if (await back(page).count()) await up(page);
  else if (await sheet(page).count()) await visit(page, 'Aujourd’hui');
  const inProject = page.locator('[data-part=project]:visible [data-item]').filter({ hasText: name });
  if (await inProject.count()) {
    await inProject.first().click();
    return;
  }
  const inDay = page.locator('[data-part=day] [data-item]').filter({ hasText: name });
  if (await inDay.count()) {
    await inDay.first().click();
    return;
  }
  await page.locator('[data-part=lead] button').first().click();
}
/** What the owner can do of it beside its one act. */
export async function other(page: Page, name: string) {
  await sheet(page).getByRole('button', { name: 'Autres actions' }).click();
  return page.getByRole('menuitem', { name });
}
/** What this window asks the system to open, once it is open itself. A browser can refuse. */
export async function links(page: Page) {
  const browser = { opened: [] as string[], refuses: false };
  await page.exposeFunction('opens', (url: string) => {
    if (browser.refuses) throw new Error('no browser');
    browser.opened.push(url);
  });
  await page.evaluate(() => {
    type Invoke = (name: string, args: { url: string }) => Promise<unknown>;
    const host = window as unknown as { opens(url: string): Promise<void>; __TAURI_INTERNALS__: { invoke: Invoke } };
    const { invoke } = host.__TAURI_INTERNALS__;
    host.__TAURI_INTERNALS__.invoke = (name, args) => (name === 'open_web_link' ? host.opens(args.url) : invoke(name, args));
  });
  return browser;
}
/** The app on the sheet of this order, opened via its project page (or Travaux finis / Aujourd’hui when read-only). */
export async function read(page: Page, one: FullOrder, more?: Parameters<typeof works>[2]) {
  const rig = await works(page, [one], more);
  const projectLink = page.locator(`[data-part=day-projects] [data-project-link="${one.project}"]`);
  if (await projectLink.count()) {
    await toProject(page, one.project);
    await lineOf(page, one.id).click();
  } else if (one.closedAt !== null) {
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
    await lineOf(page, one.id).click();
  } else {
    const row = page.locator('[data-part=day] [data-item]').filter({ hasText: one.title || one.slug }).first();
    if (await row.count()) await row.click();
    else await page.locator('[data-part=lead] button').first().click();
  }
  await sheet(page).waitFor();
  return rig;
}
