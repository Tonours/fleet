import { execFileSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { resolve } from 'node:path';

process.chdir(import.meta.dirname);
const mac = process.platform === 'darwin';
if (!mac && process.platform !== 'linux') throw new Error('Build on Linux or macOS');

// Tauri bundles every binary it finds, including the development probe.
// Stage just the window crate and keep CLI manifest edits out of the checkout.
const target = resolve('src-tauri/target');
const output = resolve(target, 'release/bundle', mac ? 'macos' : 'deb');
const version = readFileSync('../../Cargo.toml', 'utf8').match(/^version = "(.+)"$/m)?.[1];
if (!version) throw new Error('No version in the root Cargo.toml');
const stage = mkdtempSync(resolve('node_modules/.fleet-package-'));
try {
  rmSync(output, { recursive: true, force: true });
  cpSync('dist', resolve(stage, 'dist'), { recursive: true });
  for (const file of ['Cargo.toml', 'Cargo.lock', 'build.rs', 'icons', 'src', 'tauri.conf.json']) {
    cpSync(`src-tauri/${file}`, resolve(stage, 'src-tauri', file), {
      recursive: true,
      filter: path => resolve(path) !== resolve('src-tauri/src/bin'),
    });
  }
  execFileSync(resolve('node_modules/.bin/tauri'), [
    'build', '--ci', '--no-sign', '--bundles', mac ? 'app' : 'deb',
    '--config', JSON.stringify({ version, bundle: { active: true } }),
    '--', '--locked',
  ], {
    cwd: stage,
    stdio: 'inherit',
    env: { ...process.env, CARGO_TARGET_DIR: target },
  });

  // Local signing seals the bundle without using a developer account or submitting it.
  if (mac) {
    const app = resolve(output, 'Fleet Desktop.app');
    if (readdirSync(resolve(app, 'Contents/MacOS')).join() !== 'fleet-desktop') {
      throw new Error('Unexpected executables in the application');
    }
    const { bundle } = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
    const minimum = execFileSync(
      'plutil',
      ['-extract', 'LSMinimumSystemVersion', 'raw', resolve(app, 'Contents/Info.plist')],
      { encoding: 'utf8' },
    ).trim();
    if (minimum !== bundle.macOS.minimumSystemVersion) {
      throw new Error('Unexpected minimum macOS version ' + minimum);
    }
    // Converting the small window PNG to a single ICNS entry corrupts the Dock icon.
    const icon = execFileSync(
      'plutil',
      ['-extract', 'CFBundleIconFile', 'raw', resolve(app, 'Contents/Info.plist')],
      { encoding: 'utf8' },
    ).trim();
    const packaged = readFileSync(resolve(app, 'Contents/Resources', icon));
    if (!packaged.equals(readFileSync('src-tauri/icons/icon.icns'))) {
      throw new Error('Unexpected macOS application icon');
    }
    execFileSync('codesign', ['--force', '--sign', '-', app], { stdio: 'inherit' });
    execFileSync('codesign', ['--verify', '--strict', app], { stdio: 'inherit' });
  } else {
    const packages = readdirSync(output).filter(file => file.endsWith('.deb'));
    if (packages.length !== 1) throw new Error('Expected one Debian package');
    const data = execFileSync('ar', ['p', resolve(output, packages[0]), 'data.tar.gz'], {
      maxBuffer: 64 * 1024 * 1024,
    });
    const entries = execFileSync('tar', ['tzf', '-'], { input: data, encoding: 'utf8' });
    const commands = entries.split('\n').filter(path => /^usr\/bin\/.+/.test(path));
    if (commands.join() !== 'usr/bin/fleet-desktop') throw new Error('Unexpected Debian commands');
  }
} catch (error) {
  rmSync(output, { recursive: true, force: true });
  throw error;
} finally {
  rmSync(stage, { recursive: true, force: true });
}
