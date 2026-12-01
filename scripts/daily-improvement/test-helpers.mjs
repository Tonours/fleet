import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';

export const source = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
export function fixture(t) {
  const root = realpathSync.native(mkdtempSync(join(tmpdir(), 'fleet-daily-'))); chmodSync(root, 0o700);
  t.after(() => rmSync(root, { recursive: true, force: true })); return root;
}
export function file(path, text, mode = 0o600) { mkdirSync(dirname(path), { recursive: true, mode: 0o700 }); writeFileSync(path, text, { mode }); return path; }
export function executable(path, code) { file(path, '#!' + process.execPath + '\n' + code, 0o700); return path; }
export const day = '2026-11-06';
export const action = (fields = {}) => ({ category: 'context_growth', target: '', evidence: ['usage'], summary: 'Investigate growing context', nextStep: 'Compare repeated reads before changing prompts', confidence: 'low', replacementId: null, ...fields });
export const pack = { version: 1, evidence: [{ id: 'usage', kind: 'context_growth' }] };

export function plistSlots(text) {
  const interval = text.split('<key>StartCalendarInterval</key>')[1].split('<key>StandardOutPath')[0];
  return [...interval.matchAll(/<dict>(.*?)<\/dict>/g)].map(([, dict]) => {
    const n = key => dict.match(new RegExp('<key>' + key + '</key><integer>(\\d+)</integer>'))?.[1];
    return { weekday: n('Weekday') === undefined ? null : Number(n('Weekday')), hour: Number(n('Hour')), minute: Number(n('Minute')) };
  });
}

export function serviceFixture() {
  return {
    job: null, calls: [],
    read() { return this.job; },
    now() { return new Date('2026-11-20T11:00:00Z'); },
    load(paths) {
      this.calls.push('load');
      this.job = { slots: plistSlots(readFileSync(paths.plist, 'utf8')), busy: false };
    },
    unload() { this.calls.push('unload'); this.job = null; },
  };
}

export function printedJob(paths, job) {
  const label = 'com.tonours.fleet-improvement';
  const events = job.slots.map((s, i) => {
    const descriptor = ['hour', 'minute', 'weekday'].filter(k => s[k] !== null).map(k =>
      '\t\t\t\t"' + k[0].toUpperCase() + k.slice(1) + '" => ' + s[k] + '\n').join('');
    return '\t\t' + label + '.' + i + ' => {\n\t\t\tservice = ' + label + '\n\t\t\tstream = com.apple.launchd.calendarinterval\n\t\t\tdescriptor = {\n' + descriptor + '\t\t\t}\n\t\t}\n';
  }).join('');
  return 'gui/' + process.getuid() + '/' + label + ' = {\n\tpath = ' + paths.plist + '\n\tstate = ' + (job.busy ? 'running' : 'not running') +
    '\n\tprogram = ' + paths.entry + '\n\targuments = {\n\t\t' + paths.entry + '\n\t\trun\n\t}\n\tevent triggers = {\n' + events + '\t}\n}\n';
}
