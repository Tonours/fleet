import { constants, closeSync, existsSync, fsyncSync, lstatSync, mkdtempSync, openSync, readlinkSync, realpathSync, renameSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { shellQuote } from '../compress-output.mjs';
import { LEGACY_SOURCES, SOURCES, loadConfig } from './run.mjs';
import { command } from './commands.mjs';
import { fail, hash, privateDir, readJson, readRegular, withOwner, writeBytes, writeJson } from './state.mjs';

import { DEFAULT, LABEL, NAME, TZ, conflict, manifestBytes, normalize, parseManifest, refuse, registry, routinesDir, utc } from './routine.mjs';
import { idle, launchd, withServiceOwner } from './launchd.mjs';
const xml = value => value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
export function locations(home) {
  if (!isAbsolute(home) || realpathSync.native(home) !== home) fail('installation-home');
  return { state: join(home, '.local/share/fleet-improvement'), entry: join(home, '.local/bin/fleet-improvement'), plist: join(home, 'Library/LaunchAgents/' + LABEL + '.plist') };
}
export function calendar(entry, state, slots = DEFAULT) {
  const entries = normalize(slots).map(({ weekday, hour, minute }) =>
    '<dict><key>Hour</key><integer>' + hour + '</integer><key>Minute</key><integer>' + minute + '</integer>' +
    (weekday === null ? '' : '<key>Weekday</key><integer>' + weekday + '</integer>') + '</dict>');
  const interval = entries.length === 1 ? entries[0] : '<array>' + entries.join('') + '</array>';
  return `<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>Label</key><string>${LABEL}</string><key>ProgramArguments</key><array><string>${xml(entry)}</string><string>run</string></array><key>StartCalendarInterval</key>${interval}<key>StandardOutPath</key><string>${xml(join(state, 'launchd-out.log'))}</string><key>StandardErrorPath</key><string>${xml(join(state, 'launchd-error.log'))}</string><key>Umask</key><integer>63</integer><key>ProcessType</key><string>Background</string></dict></plist>\n`;
}
function put(path, bytes, mode = 0o600) {
  const fd = openSync(path, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW, mode);
  try { writeFileSync(fd, bytes); fsyncSync(fd); } finally { closeSync(fd); }
}
export function observed(path) {
  if (realpathSync.native(dirname(path)) !== dirname(path)) fail('installation-symlink-parent');
  let st; try { st = lstatSync(path); } catch (error) { if (error.code === 'ENOENT') return null; throw error; }
  if (st.uid !== process.getuid()) fail('foreign-installation');
  if (st.isSymbolicLink()) return { link: readlinkSync(path) };
  if (!st.isFile() || (st.mode & 0o077)) fail('foreign-installation');
  return { bytes: readRegular(path, 64 * 1024).toString(), mode: st.mode & 0o777 };
}
export function same(a, b) { return JSON.stringify(a) === JSON.stringify(b); }
export function setTarget(path, value, before, after) {
  if (![before, after].some(x => same(x, observed(path)))) fail('installation-target-changed');
  if (same(value, observed(path))) return;
  if (value === null) { unlinkSync(path); return; }
  const temp = join(dirname(path), '.fleet-improvement-' + process.pid + '-' + hash(path).slice(0, 12));
  try {
    if (value.link) symlinkSync(value.link, temp);
    else put(temp, value.bytes, value.mode);
    renameSync(temp, path);
  } finally { try { unlinkSync(temp); } catch (error) { if (error.code !== 'ENOENT') throw error; } }
}

export async function stage(source, home, binaries, mode = 'live') {
  const paths = locations(home);
  privateDir(paths.state);
  return withOwner(paths.state, () => {
    const sources = Object.fromEntries(SOURCES.map(path => [path, hash(readRegular(join(source, path), 4 * 1024 ** 2))]));
    const config = { version: 1, home, projects: join(home, '.claude/projects'), state: paths.state, repo: join(paths.state, 'repo'), mode, sources, binaries: {} };
    for (const key of ['node', 'pi', 'gh', 'git', 'shell']) {
      if (!isAbsolute(binaries[key])) fail('binary-path');
      config[key] = realpathSync.native(binaries[key]);
      config.binaries[key] = hash(readRegular(config[key], 128 * 1024 ** 2));
    }
    const root = join(privateDir(join(paths.state, 'versions')), hash(config));
    if (!existsSync(root)) {
      const temporary = mkdtempSync(join(dirname(root), '.stage-'));
      try {
        for (const path of SOURCES) { privateDir(dirname(join(temporary, path))); put(join(temporary, path), readRegular(join(source, path), 4 * 1024 ** 2)); }
        writeJson(join(temporary, 'config.json'), config, true);
        const pin = hash(readRegular(join(temporary, 'config.json')));
        const launcher = `#!/bin/sh\nexec /usr/bin/env -i HOME=${shellQuote(home)} PATH=/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin ETABLI_ROUTINES_DIR="\${ETABLI_ROUTINES_DIR:-}" ${shellQuote(config.node)} ${shellQuote(join(root, 'scripts/daily-improvement/run.mjs'))} --config ${shellQuote(join(root, 'config.json'))} --config-hash ${pin} "$@"\n`;
        put(join(temporary, 'launcher.sh'), launcher, 0o700);
        writeJson(join(temporary, 'manifest.json'), { version: 1, root, configHash: pin, launcherHash: hash(launcher), sources }, true);
        verifyAt(temporary, root);
        renameSync(temporary, root);
      } finally { rmSync(temporary, { recursive: true, force: true }); }
    }
    verify(root);
    return { root, ...paths };
  });
}

export function verify(root) {
  return verifyAt(root, root);
}
function verifyAt(path, root) {
  const manifest = readJson(join(path, 'manifest.json'));
  // Each staged runner continues to require its own complete source inventory.
  const inventory = Object.hasOwn(manifest.sources, 'scripts/daily-improvement/editor.mjs') ? SOURCES : LEGACY_SOURCES;
  const config = loadConfig(join(path, 'config.json'), manifest.configHash, inventory);
  if (!same(manifest.sources, config.sources)) fail('installation-pin');
  if (hash(config) !== root.split('/').at(-1) || manifest.root !== root || hash(readRegular(join(path, 'launcher.sh'))) !== manifest.launcherHash) fail('installation-pin');
  return config;
}
export function checkReceipt(paths, record) {
  if (typeof record.root !== 'string' || !/^[0-9a-f]{64}$/.test(record.root.split('/').at(-1)) ||
      dirname(record.root) !== join(paths.state, 'versions') ||
      record.before?.entry !== null || record.before?.plist !== null ||
      !same(record.after?.entry, { link: join(record.root, 'launcher.sh') }) ||
      record.after?.plist?.mode !== 0o600) conflict();
}

export function activeState(root, manifest) {
  const calendar = normalize(manifest.slots).map(({ weekday, hour, minute }) =>
    (weekday === null ? '' : ['Sun','Mon','Tue','Wed','Thu','Fri','Sat'][weekday] + ' ') +
    String(hour).padStart(2, '0') + ':' + String(minute).padStart(2, '0')).join(', ') + ' ' + TZ;
  return { root, active: true, calendar };
}

function pendingGuard(paths) {
  if (existsSync(join(paths.state, 'routine-edit.json'))) refuse('recovery', 'Retry the interrupted routine edit before changing the installation.');
}

function installedRegistry(home, record, saved, create = false) {
  const binding = record?.routine ?? saved;
  const dir = binding?.dir ?? routinesDir(home);
  if (process.env.ETABLI_ROUTINES_DIR && routinesDir(home) !== dir) conflict();
  const reg = registry(dir, create);
  if (reg.bytes !== null && binding && reg.bytes !== binding.bytes) conflict();
  const bytes = binding?.bytes ?? reg.bytes ?? manifestBytes({ v: 1, name: NAME, label: LABEL, tz: TZ, source: 'native', adopted: utc(), slots: DEFAULT });
  return { reg, binding: { dir, bytes }, manifest: parseManifest(bytes) };
}

export async function activate(root, adapter = launchd) {
  const config = verify(root), paths = locations(config.home);
  if (Intl.DateTimeFormat().resolvedOptions().timeZone !== TZ) fail('host-timezone');
  return withServiceOwner(paths.state, adapter, service => {
    pendingGuard(paths);
    for (const path of [dirname(paths.entry), dirname(paths.plist)]) {
      for (let at = path; at !== dirname(at); at = dirname(at)) if (existsSync(at) && lstatSync(at).isSymbolicLink()) fail('installation-symlink-parent');
      if (!existsSync(path)) privateDir(path);
    }
    const receipt = join(paths.state, 'activation.json'), saved = join(paths.state, 'routine-settings.json');
    let record = existsSync(receipt) ? readJson(receipt) : null;
    if (record) checkReceipt(paths, record);
    if (record && record.root !== root) {
      const prior = readJson(join(paths.state, 'active.json'));
      if (prior.active !== false || prior.root !== record.root) fail('rollback-before-new-version');
      record = null;
    }
    if (!record && (observed(paths.entry) !== null || observed(paths.plist) !== null)) fail('foreign-installation');
    if (adapter === launchd) {
      const manifest = readJson(join(root, 'manifest.json'));
      command(config.node, ['--input-type=module', '-e', 'const {loadConfig}=await import(process.argv[1]);loadConfig(process.argv[2],process.argv[3]);', pathToFileURL(join(root, 'scripts/daily-improvement/run.mjs')).href, join(root, 'config.json'), manifest.configHash], root);
    }
    const { reg, binding, manifest } = installedRegistry(config.home, record, existsSync(saved) ? readJson(saved) : null, true);
    const after = { entry: { link: join(root, 'launcher.sh') }, plist: { bytes: calendar(paths.entry, paths.state, manifest.slots), mode: 0o600 } };
    if (record && !same(record.after, after)) conflict();
    const before = record?.before ?? { entry: null, plist: null };
    const job = service.read(paths);
    if (job && (!same(job.slots, normalize(manifest.slots)) || !same(observed(paths.entry), after.entry) || !same(observed(paths.plist), after.plist))) conflict();
    if (!record?.routine) writeJson(receipt, { root, before, after, routine: binding });
    setTarget(paths.entry, after.entry, before.entry, after.entry);
    setTarget(paths.plist, after.plist, before.plist, after.plist);
    if (!job) service.load(paths);
    if (!same(service.read(paths)?.slots, normalize(manifest.slots))) conflict();
    if (reg.bytes === null) writeBytes(reg.path, binding.bytes, true);
    const active = activeState(root, manifest);
    writeJson(join(paths.state, 'active.json'), active);
    return { status: 'active', root, calendar: active.calendar };
  });
}

export async function rollback(home, adapter = launchd) {
  const paths = locations(home);
  return withServiceOwner(paths.state, adapter, service => {
    pendingGuard(paths);
    const record = readJson(join(paths.state, 'activation.json'));
    checkReceipt(paths, record);
    if (![record.before.entry, record.after.entry].some(x => same(x, observed(paths.entry))) || ![record.before.plist, record.after.plist].some(x => same(x, observed(paths.plist)))) fail('installation-target-changed');
    const saved = record.routine && installedRegistry(home, record);
    const manifest = saved?.manifest ?? { slots: DEFAULT };
    if (record.after.plist.bytes !== calendar(paths.entry, paths.state, manifest.slots)) conflict();
    const job = service.read(paths);
    if (job) {
      if (!same(job.slots, normalize(manifest.slots)) || !same(observed(paths.entry), record.after.entry) || !same(observed(paths.plist), record.after.plist)) conflict();
      idle(job, job.slots, 5, service.now());
      service.unload(paths);
      if (service.read(paths)) conflict();
    }
    setTarget(paths.entry, record.before.entry, record.before.entry, record.after.entry);
    setTarget(paths.plist, record.before.plist, record.before.plist, record.after.plist);
    if (saved) {
      writeJson(join(paths.state, 'routine-settings.json'), saved.binding);
      if (saved.reg.bytes !== null) unlinkSync(saved.reg.path);
    }
    writeJson(join(paths.state, 'active.json'), { root: record.root, active: false });
    return { status: 'rolled-back', root: record.root };
  });
}
async function main(args) {
  const action = args.shift(), options = {};
  for (let i = 0; i < args.length; i += 2) {
    if (!['--source', '--home', '--root', '--node', '--pi', '--gh', '--git', '--shell', '--mode'].includes(args[i]) || !args[i + 1] || Object.hasOwn(options, args[i])) fail('usage');
    options[args[i]] = args[i + 1];
  }
  if (action === 'stage') return stage(options['--source'], options['--home'], Object.fromEntries(['node', 'pi', 'gh', 'git', 'shell'].map(k => [k, options['--' + k]])), options['--mode'] ?? 'live');
  if (action === 'activate') return activate(options['--root']);
  if (action === 'rollback') return rollback(options['--home']);
  fail('usage');
}
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) main(process.argv.slice(2)).then(value => process.stdout.write(JSON.stringify(value) + '\n')).catch(() => { process.stderr.write('fleet-improvement: installation refused\n'); process.exitCode = 1; });
