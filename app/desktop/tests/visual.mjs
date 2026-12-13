// Run from app/desktop. One harness and one browser drive both builds.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { release, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { gunzipSync } from 'node:zlib';
import { chromium, expect } from '@playwright/test';
import { open, faint, filled } from './rig.ts';
import fixture from './board.json' with { type: 'json' };
import { pixels, requireMatch } from './visual/pixels.mjs';

const { values } = parseArgs({
  options: { base: { type: 'string' }, head: { type: 'string' }, out: { type: 'string' } },
});
if (!values.out || ![values.base, values.head].every((sha) => /^[0-9a-f]{40}$/.test(sha ?? '')))
  throw new Error('Expected --base <full SHA> --head <full SHA> --out <empty directory>');
const out = resolve(values.out);
await mkdir(out, { recursive: true });
if ((await readdir(out)).length) throw new Error('The evidence directory must be empty');
const reference = gunzipSync(await readFile(new URL('./visual/Fleet-Desktop.html.gz', import.meta.url)));
const digest = createHash('sha256').update(reference).digest('hex');
if (digest !== '07fe2aec6aafd38cf3a6218ee2e0a8ef4226e5dab9ea2f301fa50b2c79c2e49c')
  throw new Error('Unexpected design reference');

const spaces = ['Fil', 'Avec Fleet', 'Flotte', 'Mes PR', 'Reviews'];
const sizes = [[1280, 800], [1440, 900], [1920, 1080]];
const themes = ['light', 'dark'];
const scenes = sizes.flatMap(([width]) =>
  themes.flatMap((theme) => spaces.map((_, i) => width + '-' + theme + '-' + i)),
);
const options = { deviceScaleFactor: 1, locale: 'fr-FR', timezoneId: 'Europe/Paris' };
const flags = [
  '--force-color-profile=srgb', '--disable-partial-raster', '--disable-checker-imaging',
  '--run-all-compositor-stages-before-draw', '--num-raster-threads=1',
];
const manifest = {
  base: values.base, head: values.head, prototype: digest, now: fixture.at, sizes, themes, spaces,
  options, flags, platform: process.platform, release: release(), arch: process.arch, node: process.version,
  geometry: {}, repeat: {}, changes: {},
};
const temp = await mkdtemp(join(tmpdir(), 'fleet-visual-'));

async function build(sha, label) {
  const cwd = join(temp, label);
  await mkdir(cwd);
  console.log('Building', label, sha);
  const input = execFileSync('git', ['-C', '../..', 'archive', sha + ':app/desktop'], {
    maxBuffer: 64 * 1024 * 1024,
  });
  execFileSync('tar', ['-xf', '-'], { cwd, input });
  for (const args of [['ci', '--no-audit', '--no-fund'], ['run', 'build']])
    execFileSync('npm', args, { cwd, stdio: 'inherit' });
  return join(cwd, 'dist');
}

async function settle(page) {
  await page.mouse.move(0, 0);
  await page.evaluate(async () => {
    await document.fonts.ready;
    // A partial repaint can round a few edge channels differently across runs.
    const paint = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const root = document.documentElement;
    const visibility = root.style.visibility;
    root.style.visibility = 'hidden';
    await paint();
    root.style.visibility = visibility;
    await paint();
  });
}

async function capture(browser, dist, label) {
  console.log('Rendering', label);
  const dir = join(out, label);
  await mkdir(dir);
  const errors = [];
  for (const [width, height] of sizes) {
    for (const colorScheme of themes) {
      const page = await browser.newPage({ ...options, viewport: { width, height }, colorScheme });
      page.on('pageerror', (error) => errors.push(error));
      await page.clock.setFixedTime(new Date(fixture.at));
      await open(page, undefined, true, true, { dist, now: Date.parse(fixture.at) });
      await expect(page.locator('[data-part=priority]')).toBeVisible();
      if (!manifest.fonts) {
        const session = await page.context().newCDPSession(page);
        await session.send('DOM.enable');
        await session.send('CSS.enable');
        await page.evaluate(() => document.fonts.ready.then(() => {}));
        const { root } = await session.send('DOM.getDocument');
        const { nodeId } = await session.send('DOM.querySelector', { nodeId: root.nodeId, selector: '[data-part=priority] h1' });
        const { fonts } = await session.send('CSS.getPlatformFontsForNode', { nodeId });
        expect(fonts.length).toBeGreaterThan(0);
        manifest.fonts = fonts;
        await session.detach();
      }
      for (const [i, name] of spaces.entries()) {
        const key = width + '-' + colorScheme + '-' + i;
        const tab = page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name, exact: true });
        if (i) await tab.click();
        await expect(tab).toHaveAttribute('aria-current', 'page');
        await expect(page.getByRole('main', { name: 'Fleet · ' + name })).toBeVisible();
        await settle(page);
        expect((await filled(page)).length, key).toBeLessThanOrEqual(1);
        expect(await faint(page, 'texts'), key).toEqual([]);
        expect(await faint(page), key).toEqual([]);
        const geometry = await page.evaluate(() => {
          const rect = (selector) => document.querySelector(selector).getBoundingClientRect().toJSON();
          return {
            header: rect('header'), main: rect('main'), font: getComputedStyle(document.body).font,
            dark: matchMedia('(prefers-color-scheme: dark)').matches,
            overflow: document.documentElement.scrollWidth - innerWidth,
          };
        });
        expect(geometry.dark, key).toBe(colorScheme === 'dark');
        expect(geometry.overflow, key).toBe(0);
        manifest.geometry[label + '/' + key] = geometry;
        await page.screenshot({ path: join(dir, key + '.png'), animations: 'disabled', caret: 'hide' });
      }
      await page.close();
    }
  }
  if (errors.length) throw new AggregateError(errors, label);
}

async function compare(browser, left, right, counts) {
  const page = await browser.newPage();
  await page.addScriptTag({ content: 'window.comparePixels = ' + pixels.toString() });
  const dir = join(out, left + '-vs-' + right);
  await mkdir(dir);
  for (const key of scenes) {
    const file = key + '.png';
    const images = await Promise.all([left, right].map(async (label) =>
      (await readFile(join(out, label, file))).toString('base64')));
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
  requireMatch(scenes, counts);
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
  console.log(scenes.length + ' scenes identical on repeat and head');
} finally {
  await Promise.all([
    writeFile(join(out, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n'),
    browser?.close(),
    rm(temp, { recursive: true, force: true }),
  ]);
}
