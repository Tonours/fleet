import { spawnSync } from 'node:child_process';
import { constants, closeSync, openSync } from 'node:fs';
import { join } from 'node:path';
import { ownedFile, withOwner } from './state.mjs';
import { baseEnv } from '../compress-output.mjs';
import { LABEL, conflict, normalize, refuse } from './routine.mjs';

const domain = 'gui/' + process.getuid();
const target = domain + '/' + LABEL;

// Parse top-level fields and calendar descriptors at their launchctl indentation.
// Unrecognized service identity or triggers are never safe to unload.
export function parseJob(output, paths) {
  const field = name => output.match(new RegExp('^\\t' + name + ' = (.+)$', 'm'))?.[1];
  const block = name => output.match(new RegExp('^\\t' + name + ' = \\{\\n([\\s\\S]*?)^\\t\\}$', 'm'))?.[1];
  if (!output.startsWith(target + ' = {\n') || field('path') !== paths.plist || field('program') !== paths.entry ||
      block('arguments') !== '\t\t' + paths.entry + '\n\t\trun\n') conflict();
  if (field('run interval') || /\b(?:keepalive|runatload)\b/i.test(field('properties') ?? '')) conflict();
  let events = block('event triggers');
  const slots = [];
  while (events) {
    const event = events.match(/^\t\t[^\n]+ => \{\n([\s\S]*?)^\t\t\}\n/m);
    if (!event || event.index !== 0) conflict();
    const lines = event[1];
    if (!lines.split('\n').includes('\t\t\tservice = ' + LABEL) || !/^\t\t\tstream = com\.apple\.launchd\.calendarinterval(?:\.\d+)?$/m.test(lines)) conflict();
    const descriptor = lines.match(/^\t\t\tdescriptor = \{\n([\s\S]*?)^\t\t\t\}$/m);
    if (!descriptor) conflict();
    const slot = {};
    for (const line of descriptor[1].trimEnd().split('\n')) {
      const pair = line.match(/^\s*"(Hour|Minute|Weekday)" => (\d+)$/);
      if (!pair || Object.hasOwn(slot, pair[1].toLowerCase())) conflict();
      slot[pair[1].toLowerCase()] = Number(pair[2]);
    }
    slots.push(slot);
    events = events.slice(event[0].length);
  }
  try { return { slots: normalize(slots), busy: field('state') !== 'not running' || Boolean(field('pid')) }; }
  catch { conflict(); }
}

function launchctl(args, fd) {
  if (process.platform !== 'darwin') refuse('unsupported', 'This producer requires macOS launchd.');
  return spawnSync('/bin/launchctl', args, { encoding: 'utf8', env: baseEnv(), stdio: fd === undefined ? ['ignore', 'pipe', 'pipe'] : ['ignore', 'pipe', 'pipe', fd], timeout: 15000, maxBuffer: 1024 * 1024 });
}
export const launchd = {
  read(paths, fd) {
    const r = launchctl(['print', target], fd);
    if (!r.error && r.status !== 0 && /Could not find service/.test(r.stderr)) return null;
    if (r.error || r.status !== 0) refuse('apply', 'Cannot inspect the launchd service.');
    return parseJob(r.stdout, paths);
  },
  unload(paths, fd) {
    if (launchctl(['bootout', target], fd).status !== 0) refuse('apply', 'launchctl bootout failed. Check the service and retry.');
  },
  load(paths, fd) {
    if (launchctl(['bootstrap', domain, paths.plist], fd).status !== 0) refuse('apply', 'launchctl bootstrap failed. Check the plist and retry.');
  },
  now: () => new Date(),
};

// SQLite excludes the scheduled runner. A launchctl child can outlive a killed
// Node owner. It inherits this second lock on the same open file description.
export function withServiceOwner(state, service, work) {
  return withOwner(state, () => {
    if (service !== launchd) return work(service);
    const fd = openSync(ownedFile(join(state, 'launchd.lock')), constants.O_RDWR | constants.O_NOFOLLOW);
    try {
      const lock = spawnSync('/usr/bin/perl', ['-MFcntl=:flock', '-e',
        'flock(STDIN, LOCK_EX | LOCK_NB) or exit($!{EWOULDBLOCK} ? 75 : 1)'], {
        stdio: [fd, 'ignore', 'ignore'], env: { PATH: '/usr/bin:/bin' }, timeout: 5000,
      });
      if (lock.status === 75) refuse('busy', 'A launchd operation is still in progress. Retry shortly.');
      if (lock.status !== 0) refuse('apply', 'Cannot lock the launchd transaction. Check the installation.');
      return work({ now: service.now, read: paths => service.read(paths, fd),
        load: paths => service.load(paths, fd), unload: paths => service.unload(paths, fd) });
    } finally { closeSync(fd); }
  });
}

export function idle(job, slots, margin, now) {
  if (job?.busy) refuse('busy', 'Retry after the active job ends.');
  // The installer and editor both require the host timezone to be Europe/Paris.
  const minuteStart = Math.floor(now.getTime() / 60000) * 60000;
  const deadline = now.getTime() + margin * 60000;
  for (let minute = minuteStart; minute < deadline; minute += 60000) {
    const at = new Date(minute);
    if (slots.some(s => (s.weekday === null || s.weekday === at.getDay()) && s.hour === at.getHours() && s.minute === at.getMinutes())) {
      refuse('busy', 'A calendar slot is near. Retry after it passes.');
    }
  }
}
