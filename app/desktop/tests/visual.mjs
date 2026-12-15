// Run from app/desktop. One harness and one browser drive both builds.
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { comparisonExitCode } from './visual/pixels.mjs';
import { loadPrototype, runComparison } from './visual/runner.mjs';

const { values } = parseArgs({
  options: { base: { type: 'string' }, head: { type: 'string' }, out: { type: 'string' } },
});
if (!values.out || ![values.base, values.head].every((sha) => /^[0-9a-f]{40}$/.test(sha ?? '')))
  throw new Error('Expected --base <full SHA> --head <full SHA> --out <empty directory>');
if (values.base === values.head) throw new Error('Cannot compare the same commit against itself');
const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim();
if (git('rev-parse', 'HEAD') !== values.head || git('status', '--porcelain', '--', '.'))
  throw new Error('Run from a clean app/desktop checkout of --head');
const out = resolve(values.out);
await mkdir(out, { recursive: true });
if ((await readdir(out)).length) throw new Error('The evidence directory must be empty');
await loadPrototype();

// Historical five-space transition pins preserved for replaying older commits only.
// The five-space -> three-space contract uses explicit manifests, never new SHA exceptions.
const tree = (sha) => git('rev-parse', sha + '^{tree}');
const legacy = {
  redesign:
    tree(values.base) === 'c3ea339660eb695a80ebae0076baefb5a253a507' && tree(values.head) !== tree(values.base),
  introducingActivity:
    tree(values.base) === '32868c60787358630884f20dd988fea2dcba56bf' && tree(values.head) !== tree(values.base),
  introducingAdvice:
    tree(values.base) === '3bf9a7c41460d01c990c3ac7267b12afde39d806' && tree(values.head) !== tree(values.base),
  introducingAgent:
    tree(values.base) === '6ac024d1ca6e7f0c0e2f6bcdf244be6cacff8a7f' && tree(values.head) !== tree(values.base),
  introducingPersonal:
    tree(values.base) === 'f4caca296f765062340ab884f776cfd1350246ae' && tree(values.head) !== tree(values.base),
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
  for (const args of [
    ['ci', '--no-audit', '--no-fund'],
    ['run', 'build'],
  ])
    execFileSync('npm', args, { cwd, stdio: 'inherit' });
  return join(cwd, 'dist');
}

let manifest;
try {
  console.log('Evidence:', out);
  const baseDist = await build(values.base, 'base');
  const headDist = await build(values.head, 'head');
  manifest = await runComparison({
    baseDist,
    headDist,
    baseSha: values.base,
    headSha: values.head,
    out,
    legacy,
  });
} finally {
  await rm(temp, { recursive: true, force: true });
}
if (manifest.issues.length) throw new AggregateError(manifest.issues, 'Visual comparison failed');
const { comparable, changed, reviewRequired } = manifest.transition;
console.log(comparable.length + ' shared scenes compared, ' + changed.length + ' changed.');
if (reviewRequired) console.log('Visual review required before accepting the new layout.');
process.exitCode = comparisonExitCode(manifest.transition);
