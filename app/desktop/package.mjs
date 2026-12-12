import { execFileSync } from 'node:child_process';
import { cpSync, mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { resolve } from 'node:path';

const mac = process.platform === 'darwin';
if (!mac && process.platform !== 'linux') throw new Error('Build on Linux or macOS');

// Tauri bundles every binary it finds, including the development probe.
// Stage just the window crate and keep CLI manifest edits out of the checkout.
const target = resolve('src-tauri/target');
const stage = mkdtempSync(resolve('node_modules/.fleet-package-'));
try {
  cpSync('dist', resolve(stage, 'dist'), { recursive: true });
  for (const file of ['Cargo.toml', 'Cargo.lock', 'build.rs', 'icons', 'src', 'tauri.conf.json']) {
    cpSync(`src-tauri/${file}`, resolve(stage, 'src-tauri', file), {
      recursive: true,
      filter: path => path !== 'src-tauri/src/bin',
    });
  }
  execFileSync(resolve('node_modules/.bin/tauri'), [
    'build', '--ci', '--no-sign', '--bundles', mac ? 'app' : 'deb',
    '--config', JSON.stringify({ bundle: { active: true } }),
    '--', '--locked',
  ], {
    cwd: stage,
    stdio: 'inherit',
    env: { ...process.env, CARGO_TARGET_DIR: target },
  });
} finally {
  rmSync(stage, { recursive: true, force: true });
}

// Local signing seals the bundle without using a developer account or submitting it.
if (mac) {
  const app = resolve(target, 'release/bundle/macos/Fleet Desktop.app');
  if (readdirSync(resolve(app, 'Contents/MacOS')).join() !== 'fleet-desktop') {
    throw new Error('Unexpected executables in the application');
  }
  execFileSync('codesign', ['--force', '--sign', '-', app], { stdio: 'inherit' });
  execFileSync('codesign', ['--verify', '--strict', app], { stdio: 'inherit' });
}
