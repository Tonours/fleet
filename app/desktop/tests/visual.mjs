// Run from app/desktop. One harness and one browser drive both builds.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { release, tmpdir, version } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { gunzipSync } from 'node:zlib';
import { chromium, expect } from '@playwright/test';
import { open, faint, filled } from './rig.ts';
import fixture from './board.json' with { type: 'json' };
import { dialogues, referenceDesk, compareDesk } from './visual/desk.mjs';
import { missionScene, missionReference, dependencyScene } from './visual/activity.mjs';
import { personalScenes, personalReference } from './visual/personal.mjs';
import { pixels, requireMatch } from './visual/pixels.mjs';

const { values } = parseArgs({
  options: { base: { type: 'string' }, head: { type: 'string' }, out: { type: 'string' } },
});
if (!values.out || ![values.base, values.head].every((sha) => /^[0-9a-f]{40}$/.test(sha ?? '')))
  throw new Error('Expected --base <full SHA> --head <full SHA> --out <empty directory>');
const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim();
if (git('rev-parse', 'HEAD') !== values.head || git('status', '--porcelain', '--', '.'))
  throw new Error('Run from a clean app/desktop checkout of --head');
const out = resolve(values.out);
await mkdir(out, { recursive: true });
if ((await readdir(out)).length) throw new Error('The evidence directory must be empty');
const reference = gunzipSync(await readFile(new URL('./visual/Fleet-Desktop.html.gz', import.meta.url)));
const digest = createHash('sha256').update(reference).digest('hex');
if (digest !== '07fe2aec6aafd38cf3a6218ee2e0a8ef4226e5dab9ea2f301fa50b2c79c2e49c')
  throw new Error('Unexpected design reference');

// The transition expires as soon as the target includes the new desktop.
// #156 was squash-merged. Pin its exact tree, shared by both commit ids.
const tree = (sha) => git('rev-parse', sha + '^{tree}');
const redesign = tree(values.base) === 'c3ea339660eb695a80ebae0076baefb5a253a507' && tree(values.head) !== tree(values.base);
const introducingActivity = tree(values.base) === '32868c60787358630884f20dd988fea2dcba56bf' &&
  tree(values.head) !== tree(values.base);
const introducingAdvice = tree(values.base) === '3bf9a7c41460d01c990c3ac7267b12afde39d806' &&
  tree(values.head) !== tree(values.base);
const introducingAgent = tree(values.base) === '6ac024d1ca6e7f0c0e2f6bcdf244be6cacff8a7f' &&
  tree(values.head) !== tree(values.base);
const introducingPersonal = tree(values.base) === 'f4caca296f765062340ab884f776cfd1350246ae' &&
  tree(values.head) !== tree(values.base);
const prototypeScenes = new Set();
const spaces = ['Fil', 'Avec Fleet', 'Flotte', 'Mes PR', 'Reviews'];
const sizes = [
  [1280, 800],
  [1440, 900],
  [1920, 1080],
];
const themes = ['light', 'dark'];
const scenes = new Set(
  sizes.flatMap(([width]) => themes.flatMap((theme) => spaces.map((_, i) => width + '-' + theme + '-' + i))),
);
const options = { deviceScaleFactor: 1, locale: 'fr-FR', timezoneId: 'Europe/Paris' };
const flags = [
  '--force-color-profile=srgb',
  '--disable-partial-raster',
  '--disable-checker-imaging',
  '--run-all-compositor-stages-before-draw',
  '--num-raster-threads=1',
];
const manifest = {
  base: values.base,
  head: values.head,
  prototype: digest,
  now: fixture.at,
  sizes,
  themes,
  spaces,
  options,
  flags,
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
  changes: {},
};
if (process.platform === 'linux')
  manifest.system =
    (await readFile('/etc/os-release', 'utf8').catch(() => ''))
      .match(/^PRETTY_NAME=(.+)$/m)?.[1]
      ?.replace(/^(['"])(.*)\1$/, '$2') ?? version();
const temp = await mkdtemp(join(tmpdir(), 'fleet-visual-'));

async function build(sha, label) {
  const cwd = join(temp, label);
  await mkdir(cwd);
  console.log('Building', label, sha);
  const input = execFileSync('git', ['-C', '../..', 'archive', sha + ':app/desktop'], {
    maxBuffer: 64 * 1024 * 1024,
  });
  execFileSync('tar', ['-xf', '-'], { cwd, input });
  for (const args of [
    ['ci', '--no-audit', '--no-fund'],
    ['run', 'build'],
  ])
    execFileSync('npm', args, { cwd, stdio: 'inherit' });
  return join(cwd, 'dist');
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

async function photograph(page, dir, label, key) {
  const main = page.locator('main');
  await settle(page);
  const geometry = await page.evaluate(() => {
    const rect = (selector) => document.querySelector(selector).getBoundingClientRect().toJSON();
    return {
      header: rect('header'),
      main: rect('main'),
      font: getComputedStyle(document.body).font,
      dark: matchMedia('(prefers-color-scheme: dark)').matches,
      overflow: document.documentElement.scrollWidth - innerWidth,
      height: document.querySelector('main').scrollHeight,
      viewport: document.querySelector('main').clientHeight,
    };
  });
  const id = label + '/' + key;
  manifest.geometry[id] = geometry;
  const notes = label === 'head' ? manifest.issues : manifest.baselineNotes;
  const actions = await filled(page);
  if (actions.length > 1) notes.push(id + ' filled actions: ' + actions.join(', '));
  const contrast = [...(await faint(page, 'texts')), ...(await faint(page))];
  if (contrast.length) notes.push(id + ' contrast: ' + contrast.join(', '));
  if (geometry.overflow) notes.push(id + ' horizontal overflow: ' + geometry.overflow);
  if (geometry.dark !== key.includes('-dark-')) manifest.issues.push(id + ' wrong theme');

  // Keep the initial feed page intact. A real scroll near the end fetches older rows.
  // The feed interaction suite exercises that pagination separately.
  if (key.endsWith('-0'))
    await main.evaluate((element) => {
      element.addEventListener('scroll', (event) => event.stopImmediatePropagation(), true);
    });
  const { height, viewport } = geometry;
  if (!viewport) throw new Error(id + ' empty viewport');
  geometry.offsets = {};
  // A taller header can push an extra strip of the same content below the fold.
  // Match that final viewport on the old build too. The new feed is longer.
  const minimum = !redesign
    ? 1
    : key.endsWith('-0')
      ? 4
      : height > viewport && label !== 'head'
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

async function unchanged(page, dir, label, key) {
  // The new bar is 13 CSS pixels taller. Match the available height for a
  // separate strict capture, leaving all full-frame comparisons untouched.
  const viewport = page.viewportSize();
  const top = await page.locator('header').evaluate((el) => el.getBoundingClientRect().bottom);
  expect(top).toBe(label === 'head' ? 62 : 49);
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

async function capture(browser, dist, label) {
  console.log('Rendering', label);
  const dir = join(out, label);
  await mkdir(dir);
  const design = join(out, 'prototype');
  if (redesign && label === 'head') await mkdir(design);
  for (const [width, height] of sizes) {
    for (const colorScheme of themes) {
      const page = await browser.newPage({ ...options, viewport: { width, height }, colorScheme });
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
          { dist, now, compare: true, due: now + 45 * 60_000 },
        );
        await expect(page.getByRole('button', { name: 'Actualiser', exact: true })).toHaveAttribute(
          'aria-disabled',
          'false',
        );
        await expect(page.locator('[data-part=priority]')).toBeVisible();
        const desk = !redesign || label === 'head';
        if (desk) await expect(page.getByRole('button', { name: /Agrandir.*Griser/ })).toBeVisible();
        if (!manifest.fonts) {
          const session = await page.context().newCDPSession(page);
          await session.send('DOM.enable');
          await session.send('CSS.enable');
          await page.evaluate(() => document.fonts.ready.then(() => {}));
          const { root } = await session.send('DOM.getDocument');
          manifest.fonts = {};
          for (const selector of ['[data-part=priority] h1', '[data-part=priority] p']) {
            const { nodeId } = await session.send('DOM.querySelector', { nodeId: root.nodeId, selector });
            const { fonts } = await session.send('CSS.getPlatformFontsForNode', { nodeId });
            expect(fonts.length).toBeGreaterThan(0);
            manifest.fonts[selector] = fonts;
          }
          await session.detach();
        }
        for (const [i, name] of spaces.entries()) {
          key = prefix + '-' + i;
          const tab = page
            .getByRole('navigation', { name: 'Espaces' })
            .getByRole('button', { name, exact: true });
          if (i) await tab.click();
          await expect(tab).toHaveAttribute('aria-current', 'page');
          await expect(page.getByRole('main', { name: 'Fleet · ' + name })).toBeVisible();
          if (name === 'Fil') await expect(page.locator('[data-part=return]')).toBeVisible();
          if (name === 'Avec Fleet')
            await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toBeEditable();
          await photograph(page, dir, label, key);
          if (i && redesign) await unchanged(page, dir, label, key);
        }
        await page.locator('main').evaluate((el) => {
          el.scrollTop = 0;
        });
        await dialogues(page, async (name, box) => {
          const scene = prefix + '-' + name;
          scenes.add(scene);
          manifest.geometry[label + '/' + scene] = box;
          // Keep the dialog interior, excluding the translucent outer corners.
          const clip = { x: box.x + 8, y: box.y + 8, width: box.width - 16, height: box.height - 16 };
          await page.screenshot({
            path: join(dir, scene + '.png'),
            clip,
            animations: 'disabled',
            caret: 'hide',
          });
        });
        if (desk) {
          await page
            .getByRole('navigation', { name: 'Espaces' })
            .getByRole('button', { name: 'Fil', exact: true })
            .click();
          await page.locator('main').evaluate((el) => {
            el.scrollTop = 0;
          });
          if (!manifest.design[prefix]) {
            const ref = await browser.newPage({ ...options, viewport: { width, height }, colorScheme });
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
        const agents = await browser.newPage({ ...options, viewport: { width, height }, colorScheme });
        agents.setDefaultTimeout(5000);
        agents.on('pageerror', report);
        try {
          await dependencyScene(agents, dist, now, join(dir, key + '.png'), settle, !introducingActivity || label === 'head');
        } finally {
          await agents.close();
        }
        // Keep all existing scenes strict. Only the new mission view lacks a witness on the parent.
        for (const [name, introduced] of [['work', introducingActivity], ['advice', introducingAdvice], ['agent', introducingAgent]]) {
          if (introduced && label !== 'head') continue;
          key = prefix + '-' + name;
          (introduced ? prototypeScenes : scenes).add(key);
          const mission = await browser.newPage({ ...options, viewport: { width, height }, colorScheme });
          mission.setDefaultTimeout(5000);
          mission.on('pageerror', report);
          try {
            const box = await missionScene(mission, dist, now, join(dir, key + '.png'), settle, name);
            manifest.geometry[label + '/' + key] = box;
            if (introduced) {
              const ref = await browser.newPage({ ...options, viewport: { width, height }, colorScheme });
              try {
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
        if (!introducingPersonal || label === 'head') {
          const context = { ...options, viewport: { width, height }, colorScheme };
          const pulls = await browser.newPage(context);
          pulls.setDefaultTimeout(5000);
          pulls.on('pageerror', report);
          try {
            const rail = await personalScenes(pulls, dist, now, dir, prefix, settle, (scene) =>
              (introducingPersonal ? prototypeScenes : scenes).add(scene),
            );
            manifest.geometry[label + '/' + prefix + '-personal'] = rail;
            if (introducingPersonal) {
              const ref = await browser.newPage(context);
              try {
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
}

async function compare(browser, left, right, counts) {
  const page = await browser.newPage();
  await page.addScriptTag({ content: 'window.comparePixels = ' + pixels.toString() });
  const dir = join(out, left + '-vs-' + right);
  await mkdir(dir);
  const available = await Promise.all(
    [left, right].map(async (label) => new Set(await readdir(join(out, label)))),
  );
  const keys = left === 'prototype' ? prototypeScenes : scenes;
  for (const key of keys) {
    const file = key + '.png';
    if (!available.every((files) => files.has(file))) continue;
    const images = await Promise.all(
      [left, right].map(async (label) => (await readFile(join(out, label, file))).toString('base64')),
    );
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
  }
  await page.close();
  try {
    for (const key of keys) {
      if (!(key in counts)) manifest.issues.push(left + '-vs-' + right + ' missing ' + key);
    }
    const strict = left === 'prototype' ? [] : [...keys].filter(
      (key) => right === 'repeat' || (redesign ? /-(content-\d+|help|search)$/.test(key)
        : !introducingActivity || !key.endsWith('-dependency')),
    );
    requireMatch(strict, counts);
  } catch (error) {
    manifest.issues.push(left + '-vs-' + right + ' ' + String(error));
  }
}

let browser;
try {
  console.log('Evidence:', out);
  const base = await build(values.base, 'base');
  const head = await build(values.head, 'head');
  browser = await chromium.launch({ args: flags });
  manifest.browser = browser.version();
  await capture(browser, base, 'base');
  await capture(browser, base, 'repeat');
  await compare(browser, 'base', 'repeat', manifest.repeat);
  await capture(browser, head, 'head');
  await compare(browser, 'base', 'head', manifest.changes);
  if (prototypeScenes.size) await compare(browser, 'prototype', 'head', manifest.designChanges);
} catch (error) {
  manifest.issues.push(String(error));
  throw error;
} finally {
  await Promise.all([
    writeFile(join(out, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n'),
    browser?.close(),
    rm(temp, { recursive: true, force: true }),
  ]);
}
if (manifest.issues.length) throw new AggregateError(manifest.issues, 'Visual comparison failed');
console.log(scenes.size + ' scenes verified');
