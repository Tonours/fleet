import { createHash } from 'node:crypto';
import { mkdir, readFile, readdir, realpath, writeFile } from 'node:fs/promises';
import { release, version } from 'node:os';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import { chromium, expect } from '@playwright/test';
import { open, faint, filled } from '../rig.ts';
import fixture from '../board.json' with { type: 'json' };
import {
  dialogues,
  read,
  referenceDesk,
  compareDesk,
  compareChiefDecision,
  conversationScene,
  worksScene,
} from './desk.mjs';
import { missionScene, missionReference, dependencyScene } from './activity.mjs';
import { personalScenes, personalReference } from './personal.mjs';
import {
  SIZES,
  THEMES,
  detectManifest,
  expectedManifestScenes,
  planComparison,
  summarizeManifest,
} from './manifests.mjs';
import { pixels, requireMatch, requirePresent, evaluateComparison } from './pixels.mjs';

export const PROTOTYPE_SHA256 = '07fe2aec6aafd38cf3a6218ee2e0a8ef4226e5dab9ea2f301fa50b2c79c2e49c';

export const BROWSER_OPTIONS = { deviceScaleFactor: 1, locale: 'fr-FR', timezoneId: 'Europe/Paris' };
export const BROWSER_FLAGS = [
  '--force-color-profile=srgb',
  '--disable-partial-raster',
  '--disable-checker-imaging',
  '--run-all-compositor-stages-before-draw',
  '--num-raster-threads=1',
];

function isCandidateLabel(label) {
  return label === 'head' || label === 'head-repeat';
}

export async function loadPrototype() {
  const reference = gunzipSync(await readFile(new URL('./Fleet-Desktop.html.gz', import.meta.url)));
  const digest = createHash('sha256').update(reference).digest('hex');
  if (digest !== PROTOTYPE_SHA256) throw new Error('Unexpected design reference');
  return { reference, digest };
}

async function settle(page) {
  await page.mouse.move(0, 0);
  const previous = await page.evaluate(async () => {
    await document.fonts.ready;
    const root = document.documentElement;
    const visibility = root.style.visibility;
    root.style.visibility = 'hidden';
    return visibility;
  });
  // Flush a hidden frame to avoid partial rasterization without advancing timers.
  await page.screenshot({ clip: { x: 0, y: 0, width: 1, height: 1 } });
  await page.evaluate((visibility) => {
    document.documentElement.style.visibility = visibility;
  }, previous);
}

/** The name of the bar and the pages that it leads to: the day alone has its place there once a menu holds the others. */
async function readNavigation(page) {
  const names = (parts) =>
    parts.evaluateAll((all) => all.map((el) => (el.querySelector(':scope > span')?.textContent ?? el.textContent ?? '').trim()));
  const bar = page.getByRole('navigation', { name: /^(Espaces|Travaux ouverts)$/ });
  const name = await bar.getAttribute('aria-label');
  const views = bar.getByRole('button', { name: 'Autres vues' });
  if (!(await views.count())) {
    return [await names(name === 'Travaux ouverts' ? bar.locator('[data-tab]') : bar.getByRole('button')), name];
  }
  await views.press('Enter');
  await expect(page.getByRole('menuitem').first()).toBeVisible();
  const labels = [...(await names(bar.locator('[data-tab]'))), ...(await names(page.getByRole('menuitem')))];
  await page.keyboard.press('Escape');
  await page.clock.runFor(64);
  await expect(page.getByRole('menu')).toHaveCount(0);
  return [labels, name];
}

export async function runComparison({
  baseDist,
  headDist,
  baseSha,
  headSha,
  out,
  sizes = SIZES,
  themes = THEMES,
  legacy = {},
}) {
  if (baseSha === headSha || (await realpath(baseDist)) === (await realpath(headDist))) {
    throw new Error('Expected separate reference and candidate builds from distinct commits');
  }
  const {
    redesign = false,
    introducingActivity = false,
    introducingAdvice = false,
    introducingAgent = false,
    introducingPersonal = false,
  } = legacy;
  const { reference, digest } = await loadPrototype();
  const prototypeScenes = new Set();
  const manifest = {
    base: baseSha,
    head: headSha,
    prototype: digest,
    now: fixture.at,
    sizes,
    themes,
    manifests: { base: null, head: null },
    transition: null,
    options: BROWSER_OPTIONS,
    flags: BROWSER_FLAGS,
    platform: process.platform,
    system: version(),
    release: release(),
    arch: process.arch,
    node: process.version,
    design: {},
    designChanges: {},
    issues: [],
    baselineNotes: [],
    geometry: {},
    repeat: {},
    headRepeat: {},
    changes: {},
  };
  if (process.platform === 'linux')
    manifest.system =
      (await readFile('/etc/os-release', 'utf8').catch(() => ''))
        .match(/^PRETTY_NAME=(.+)$/m)?.[1]
        ?.replace(/^(['"])(.*)\1$/, '$2') ?? version();

  const notesFor = (label) => (isCandidateLabel(label) ? manifest.issues : manifest.baselineNotes);

  function legacyExcludedRoles(buildManifest) {
    const excluded = new Set();
    if (buildManifest.id !== 'five-space') return excluded;
    if (redesign) {
      for (const role of ['compare', 'zoom', 'focus']) excluded.add(role);
    }
    if (introducingActivity) excluded.add('work');
    if (introducingAdvice) excluded.add('advice');
    if (introducingAgent) excluded.add('agent');
    if (introducingPersonal) {
      for (const role of ['personal-pr', 'personal-comments', 'personal-ci', 'personal-files', 'personal-demo'])
        excluded.add(role);
    }
    return excluded;
  }

  async function photograph(page, dir, label, key, space, scenes, isFiveSpace) {
    const scroller = space.scroller ?? 'main';
    const main = page.locator(scroller);
    await settle(page);
    const geometry = await page.evaluate((scroller) => {
      const rect = (selector) => document.querySelector(selector).getBoundingClientRect().toJSON();
      return {
        header: rect('header'),
        main: rect('main'),
        font: getComputedStyle(document.body).font,
        dark: matchMedia('(prefers-color-scheme: dark)').matches,
        overflow: document.documentElement.scrollWidth - innerWidth,
        height: document.querySelector(scroller).scrollHeight,
        viewport: document.querySelector(scroller).clientHeight,
      };
    }, scroller);
    const id = label + '/' + key;
    manifest.geometry[id] = geometry;
    const notes = notesFor(label);
    const actions = await filled(page);
    if (actions.length > 1) notes.push(id + ' filled actions: ' + actions.join(', '));
    const contrast = [...(await faint(page, 'texts')), ...(await faint(page))];
    if (contrast.length) notes.push(id + ' contrast: ' + contrast.join(', '));
    if (geometry.overflow) notes.push(id + ' horizontal overflow: ' + geometry.overflow);
    if (geometry.dark !== key.includes('-dark-')) manifest.issues.push(id + ' wrong theme');

    // Keep the initial feed page intact. A real scroll near the end fetches older rows.
    // The feed interaction suite exercises that pagination separately.
    if (space.freezeScroll)
      await main.evaluate((element) => {
        element.addEventListener('scroll', (event) => event.stopImmediatePropagation(), true);
      });
    const { height, viewport } = geometry;
    if (!viewport) throw new Error(id + ' empty viewport');
    geometry.offsets = {};
    // A taller header can push an extra strip of the same content below the fold.
    // Match that final viewport on the old build too. The new feed is longer.
    const minimum =
      !isFiveSpace || !redesign
        ? 1
        : space.key === 'feed'
          ? 4
          : height > viewport && !isCandidateLabel(label)
            ? Math.ceil(height / (viewport - 13))
            : 1;
    for (let n = 0; n < minimum || n * viewport < height; n++) {
      const scene = n ? key + '-' + n : key;
      scenes.add(scene);
      const offset = Math.min(n * viewport, height - viewport);
      await main.evaluate((element, y) => {
        element.scrollTop = y;
      }, offset);
      await settle(page);
      const actual = await main.evaluate((element) => element.scrollTop);
      geometry.offsets[scene] = actual;
      if (actual !== offset) manifest.issues.push(id + ' expected scroll offset ' + offset + ', got ' + actual);
      await page.screenshot({ path: join(dir, scene + '.png'), animations: 'disabled', caret: 'hide' });
    }
  }

  async function unchanged(page, dir, label, key, scenes) {
    // The new bar is 13 CSS pixels taller. Match the available height for a
    // separate strict capture, leaving all full-frame comparisons untouched.
    const viewport = page.viewportSize();
    const top = await page.locator('header').evaluate((el) => el.getBoundingClientRect().bottom);
    expect(top).toBe(isCandidateLabel(label) ? 62 : 49);
    const gap = top === 62 ? null : await page.addStyleTag({ content: '#app > header { margin-bottom:13px }' });
    try {
      const main = page.locator('main');
      const [height, step] = await main.evaluate((el) => [el.scrollHeight, el.clientHeight]);
      expect(step).toBe(viewport.height - 94);
      expect((await main.boundingBox()).y).toBe(94);
      for (let i = 0; i * step < height; i++) {
        const scene = key + '-content-' + i;
        scenes.add(scene);
        await main.evaluate(
          (el, y) => {
            el.scrollTop = y;
          },
          Math.min(i * step, height - step),
        );
        await settle(page);
        const clip = { x: 0, y: 62, width: viewport.width, height: viewport.height - 62 };
        await page.screenshot({ path: join(dir, scene + '.png'), clip, caret: 'hide', animations: 'disabled' });
      }
      await main.evaluate((el) => {
        el.scrollTop = 0;
      });
    } finally {
      await gap?.evaluate((el) => el.remove());
    }
  }

  async function capture(browser, dist, label, { expectedManifest = null } = {}) {
    console.log('Rendering', label);
    const dir = join(out, label);
    await mkdir(dir);
    const design = join(out, 'prototype');
    let buildManifest = expectedManifest;
    let scenes = buildManifest
      ? expectedManifestScenes(buildManifest, sizes, themes, legacyExcludedRoles(buildManifest))
      : null;

    for (const [width, height] of sizes) {
      for (const colorScheme of themes) {
        const page = await browser.newPage({ ...BROWSER_OPTIONS, viewport: { width, height }, colorScheme });
        const prefix = width + '-' + colorScheme;
        page.setDefaultTimeout(5000);
        let key = prefix;
        const report = (error) => manifest.issues.push(label + '/' + key + ' ' + String(error));
        page.on('pageerror', report);
        try {
          // Pause before navigation so the recurring snapshot cannot race a screenshot.
          const now = Date.parse(fixture.at);
          await page.clock.install({ time: now - 60_000 });
          await page.clock.pauseAt(now);
          let snapshots = 0;
          await open(
            page,
            (board) => {
              snapshots++;
              board.desktop.missionActivity = true;
            },
            true,
            true,
            { dist, now, compare: true, due: now + 45 * 60_000, today: true },
          );
          await read(page);
          await expect(page.locator('[data-part=priority], [data-part=lead]')).toBeVisible();

          const detected = detectManifest(...(await readNavigation(page)));
          if (!buildManifest) {
            buildManifest = detected;
            scenes = expectedManifestScenes(buildManifest, sizes, themes, legacyExcludedRoles(buildManifest));
          } else if (detected.id !== buildManifest.id) {
            throw new Error(
              'Manifest mismatch across viewports for ' +
                label +
                ': expected ' +
                buildManifest.id +
                ', got ' +
                detected.id,
            );
          }

          const isFiveSpace = buildManifest.id === 'five-space';
          const bar = page.getByRole('navigation', { name: buildManifest.bar });
          const inMenu = buildManifest.bar === 'Travaux ouverts';
          const desk = isFiveSpace && (!redesign || isCandidateLabel(label));
          if (desk) await expect(page.getByRole('button', { name: /Agrandir.*Griser/ })).toBeVisible();
          if (isFiveSpace && redesign && isCandidateLabel(label)) await mkdir(design, { recursive: true });

          if (!manifest.fonts?.[label]) {
            const session = await page.context().newCDPSession(page);
            await session.send('DOM.enable');
            await session.send('CSS.enable');
            await page.evaluate(() => document.fonts.ready.then(() => {}));
            const { root } = await session.send('DOM.getDocument');
            manifest.fonts ??= {};
            manifest.fonts[label] = {};
            for (const selector of buildManifest.fontSelectors) {
              const { nodeId } = await session.send('DOM.querySelector', { nodeId: root.nodeId, selector });
              expect(nodeId, selector).toBeGreaterThan(0);
              const { fonts } = await session.send('CSS.getPlatformFontsForNode', { nodeId });
              expect(fonts.length, selector).toBeGreaterThan(0);
              manifest.fonts[label][selector] = fonts;
            }
            await session.detach();
          }

          for (const [i, space] of buildManifest.spaces.entries()) {
            key = prefix + '-' + space.key;
            // The day says how many works wait after its name.
            const tab = bar.getByRole('button', { name: new RegExp('^' + space.label) });
            if (i) await (inMenu ? page.keyboard.press(String(i)) : tab.click());
            await expect(tab).toHaveAttribute('aria-current', 'page');
            await expect(page.getByRole('main', { name: space.main })).toBeVisible();
            if (space.expectReturn) await expect(page.locator('[data-part=return]')).toBeVisible();
            if (space.expectComposer)
              await expect(page.getByRole('textbox', { name: /^Message (à Fleet|au Chief)$/ })).toBeEditable();
            await photograph(page, dir, label, key, space, scenes, isFiveSpace);
            if (isFiveSpace && i && redesign) await unchanged(page, dir, label, key, scenes);
          }

          await page.locator('main').evaluate((el) => {
            el.scrollTop = 0;
          });
          await dialogues(
            page,
            async (name, box) => {
              const scene = prefix + '-' + name;
              key = scene;
              scenes.add(scene);
              // Record dialog geometry separately while keeping fixed viewport screenshots.
              manifest.geometry[label + '/' + scene] = box;
              const notes = notesFor(label);
              const actions = await filled(page);
              if (actions.length > 1) notes.push(label + '/' + scene + ' filled actions: ' + actions.join(', '));
              const contrast = [...(await faint(page, 'texts')), ...(await faint(page))];
              if (contrast.length) notes.push(label + '/' + scene + ' contrast: ' + contrast.join(', '));
              await page.screenshot({
                path: join(dir, scene + '.png'),
                animations: 'disabled',
                caret: 'hide',
              });
            },
            settle,
          );

          if (isFiveSpace) {
            if (desk) {
              await bar.getByRole('button', { name: 'Fil', exact: true }).click();
              await page.locator('main').evaluate((el) => {
                el.scrollTop = 0;
              });
              if (!manifest.design[prefix]) {
                const ref = await browser.newPage({ ...BROWSER_OPTIONS, viewport: { width, height }, colorScheme });
                try {
                  await mkdir(design, { recursive: true });
                  manifest.design[prefix] = await referenceDesk(ref, reference.toString(), design, prefix);
                } finally {
                  await ref.close();
                }
              }
              await compareDesk(
                page,
                manifest.design[prefix],
                async (name) => {
                  const scene = prefix + '-' + name;
                  key = scene;
                  (redesign ? prototypeScenes : scenes).add(scene);
                  if (name === 'compare') await settle(page);
                  else await page.mouse.move(0, 0);
                  await page.screenshot({
                    path: join(dir, scene + '.png'),
                    animations: 'disabled',
                    caret: 'hide',
                  });
                },
                (metrics) => {
                  manifest.geometry[label + '/' + prefix + '-compare'] = metrics;
                },
              );
            }
            expect(snapshots, prefix).toBe(1);

            key = prefix + '-dependency';
            scenes.add(key);
            const agents = await browser.newPage({ ...BROWSER_OPTIONS, viewport: { width, height }, colorScheme });
            agents.setDefaultTimeout(5000);
            agents.on('pageerror', report);
            try {
              await dependencyScene(
                agents,
                dist,
                now,
                join(dir, key + '.png'),
                settle,
                !introducingActivity || isCandidateLabel(label),
              );
            } finally {
              await agents.close();
            }

            for (const [name, introduced] of [
              ['work', introducingActivity],
              ['advice', introducingAdvice],
              ['agent', introducingAgent],
            ]) {
              if (introduced && !isCandidateLabel(label)) continue;
              key = prefix + '-' + name;
              (introduced ? prototypeScenes : scenes).add(key);
              const mission = await browser.newPage({
                ...BROWSER_OPTIONS,
                viewport: { width, height },
                colorScheme,
              });
              mission.setDefaultTimeout(5000);
              mission.on('pageerror', report);
              try {
                const box = await missionScene(mission, dist, now, join(dir, key + '.png'), settle, name);
                manifest.geometry[label + '/' + key] = box;
                if (introduced) {
                  const ref = await browser.newPage({
                    ...BROWSER_OPTIONS,
                    viewport: { width, height },
                    colorScheme,
                  });
                  try {
                    await mkdir(design, { recursive: true });
                    const expected = await missionReference(ref, reference.toString(), design, prefix, name);
                    manifest.geometry['prototype/' + key] = expected;
                    for (const axis of ['x', 'y', 'width']) expect(box[axis], key).toBe(expected[axis]);
                  } finally {
                    await ref.close();
                  }
                }
              } finally {
                await mission.close();
              }
            }
          } else {
            if (buildManifest.roleSet.has('chief')) {
              await (inMenu ? page.keyboard.press('1') : bar.getByRole('button', { name: 'Fleet', exact: true }).click());
            } else {
              await page.keyboard.press('0');
              await page.locator('[data-part=day]').evaluate((el) => {
                el.scrollTop = 0;
              });
            }
            await compareChiefDecision(
              page,
              async (name) => {
                const scene = prefix + '-' + name;
                key = scene;
                scenes.add(scene);
                await page.screenshot({
                  path: join(dir, scene + '.png'),
                  animations: 'disabled',
                  caret: 'hide',
                });
              },
              (name, metrics) => {
                manifest.geometry[label + '/' + prefix + '-' + name] = metrics;
              },
              settle,
            );
            if (inMenu) {
              key = prefix + '-works';
              scenes.add(key);
              await worksScene(page, join(dir, key + '.png'), settle);
            }
            expect(snapshots, prefix).toBe(1);

            key = prefix + '-conversation';
            scenes.add(key);
            const conversation = await browser.newPage({
              ...BROWSER_OPTIONS,
              viewport: { width, height },
              colorScheme,
            });
            conversation.setDefaultTimeout(5000);
            conversation.on('pageerror', report);
            try {
              const { geometry, notes } = await conversationScene(
                conversation,
                dist,
                now,
                join(dir, key + '.png'),
                settle,
                colorScheme === 'dark',
              );
              manifest.geometry[label + '/' + key] = geometry;
              for (const note of notes) notesFor(label).push(label + '/' + key + ' ' + note);
            } finally {
              await conversation.close();
            }
          }

          if (!isFiveSpace || !introducingPersonal || isCandidateLabel(label)) {
            const context = { ...BROWSER_OPTIONS, viewport: { width, height }, colorScheme };
            const pulls = await browser.newPage(context);
            pulls.setDefaultTimeout(5000);
            pulls.on('pageerror', report);
            try {
              const rail = await personalScenes(pulls, dist, now, dir, prefix, settle, (scene) =>
                (isFiveSpace && introducingPersonal ? prototypeScenes : scenes).add(scene),
              );
              manifest.geometry[label + '/' + prefix + '-personal-rail'] = rail;
              if (isFiveSpace && introducingPersonal) {
                const ref = await browser.newPage(context);
                try {
                  await mkdir(design, { recursive: true });
                  const expected = await personalReference(ref, reference.toString(), design, prefix);
                  manifest.geometry['prototype/' + prefix + '-personal'] = expected;
                  for (const axis of ['x', 'y', 'width']) expect(rail[axis], prefix).toBe(expected[axis]);
                } finally {
                  await ref.close();
                }
              }
            } finally {
              await pulls.close();
            }
          }
        } catch (error) {
          report(error);
        } finally {
          await page.close();
        }
      }
    }
    if (!buildManifest || !scenes) throw new Error('Failed to detect build manifest for ' + label);
    return { manifest: buildManifest, scenes };
  }

  async function compare(browser, left, right, keys, counts) {
    if (left === right) throw new Error('Refusing to compare a build against itself');
    const page = await browser.newPage();
    await page.addScriptTag({ content: 'window.comparePixels = ' + pixels.toString() });
    const dir = join(out, left + '-vs-' + right);
    await mkdir(dir);
    const available = await Promise.all(
      [left, right].map(async (label) => new Set(await readdir(join(out, label)))),
    );
    try {
      for (const key of keys) {
        const file = key + '.png';
        if (!available[0].has(file)) {
          manifest.issues.push(left + '-vs-' + right + ' missing ' + left + '/' + key);
          continue;
        }
        if (!available[1].has(file)) {
          manifest.issues.push(left + '-vs-' + right + ' missing ' + right + '/' + key);
          continue;
        }
        const images = await Promise.all(
          [left, right].map(async (label) => (await readFile(join(out, label, file))).toString('base64')),
        );
        try {
          const result = await page.evaluate(async ([a, b]) => {
            async function decode(data) {
              const image = new Image();
              image.src = 'data:image/png;base64,' + data;
              await image.decode();
              const canvas = document.createElement('canvas');
              canvas.width = image.width;
              canvas.height = image.height;
              const context = canvas.getContext('2d');
              context.drawImage(image, 0, 0);
              return context.getImageData(0, 0, image.width, image.height);
            }
            const first = await decode(a);
            const { count, diff } = window.comparePixels(first, await decode(b));
            const canvas = document.createElement('canvas');
            canvas.width = first.width;
            canvas.height = first.height;
            canvas.getContext('2d').putImageData(new ImageData(diff, first.width, first.height), 0, 0);
            return { count, png: canvas.toDataURL().split(',')[1] };
          }, images);
          counts[key] = result.count;
          await writeFile(join(dir, file), Buffer.from(result.png, 'base64'));
        } catch (error) {
          manifest.issues.push(left + '-vs-' + right + ' ' + key + ': ' + String(error));
        }
      }
    } finally {
      await page.close();
    }
  }

  let browser;
  try {
    browser = await chromium.launch({ args: BROWSER_FLAGS });
    manifest.browser = browser.version();

    const baseRun = await capture(browser, baseDist, 'base');
    const repeatRun = await capture(browser, baseDist, 'repeat', { expectedManifest: baseRun.manifest });
    const repeatKeys = [...new Set([...baseRun.scenes, ...repeatRun.scenes])].sort();
    await compare(browser, 'base', 'repeat', repeatKeys, manifest.repeat);
    try {
      requireMatch(repeatKeys, manifest.repeat);
    } catch (error) {
      manifest.issues.push('base-vs-repeat ' + String(error));
    }

    const headRun = await capture(browser, headDist, 'head');
    manifest.manifests.base = summarizeManifest(baseRun.manifest, baseRun.scenes);
    manifest.manifests.head = summarizeManifest(headRun.manifest, headRun.scenes);

    const isTransition = baseRun.manifest.id !== headRun.manifest.id;
    if (isTransition) {
      const headRepeatRun = await capture(browser, headDist, 'head-repeat', { expectedManifest: headRun.manifest });
      const headRepeatKeys = [...new Set([...headRun.scenes, ...headRepeatRun.scenes])].sort();
      await compare(browser, 'head', 'head-repeat', headRepeatKeys, manifest.headRepeat);
      try {
        requireMatch(headRepeatKeys, manifest.headRepeat);
      } catch (error) {
        manifest.issues.push('head-vs-head-repeat ' + String(error));
      }
    }

    const plan = planComparison({
      baseManifest: baseRun.manifest,
      headManifest: headRun.manifest,
      baseScenes: baseRun.scenes,
      headScenes: headRun.scenes,
      sameCommit: baseSha === headSha,
      legacyAllowDiff: (key) =>
        baseRun.manifest.id === 'five-space' &&
        ((redesign && !/-(content-\d+|help|search)$/.test(key)) ||
          (introducingActivity && key.endsWith('-dependency'))),
    });

    await compare(browser, 'base', 'head', plan.comparable, manifest.changes);
    try {
      manifest.transition = evaluateComparison({
        plan,
        repeatCounts: manifest.repeat,
        headRepeatCounts: isTransition ? manifest.headRepeat : undefined,
        changeCounts: manifest.changes,
        leftLabel: 'base',
        rightLabel: 'head',
      });
    } catch (error) {
      manifest.transition = {
        kind: plan.kind,
        from: plan.from,
        to: plan.to,
        reviewRequired: plan.reviewRequired,
        comparable: plan.comparable,
        retired: plan.retired,
        added: plan.added,
      };
      manifest.issues.push('base-vs-head ' + String(error));
    }

    if (prototypeScenes.size) {
      const protoKeys = [...prototypeScenes].sort();
      await compare(browser, 'prototype', 'head', protoKeys, manifest.designChanges);
      try {
        requirePresent(protoKeys, manifest.designChanges);
      } catch (error) {
        manifest.issues.push('prototype-vs-head ' + String(error));
      }
    }
  } catch (error) {
    manifest.issues.push(String(error));
    throw error;
  } finally {
    await Promise.all([
      writeFile(join(out, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n'),
      browser?.close(),
    ]);
  }
  return manifest;
}
