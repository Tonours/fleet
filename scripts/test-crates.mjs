import { execFileSync } from 'node:child_process';
import { cpSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The test targets that this script writes, and the folder that holds a copy of `tests/` for their modules. */
const GROUP = 'suite';
const GENERATED = new RegExp(`^${GROUP}_\\d+$`);

/** The integration tests that Cargo itself finds: the name of each file of `tests/`. Cargo gives `test: false` to a benchmark. */
export function testFiles(root) {
  const args = ['metadata', '--no-deps', '--locked', '--format-version', '1'];
  const { packages } = JSON.parse(execFileSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 26 }));
  const targets = packages.flatMap(({ targets }) => targets)
    .filter(({ kind, name, test }) => test && kind[0] !== 'lib' && kind[0] !== 'bin' && !GENERATED.test(name));
  for (const { kind, name, src_path, 'required-features': features } of targets) {
    if (features?.length) throw new Error(`${name} has required-features, which only Cargo can resolve. Gate its content with #![cfg(feature = "...")] instead`);
    if (kind[0] !== 'test' || !src_path.endsWith(`/tests/${name}.rs`)) throw new Error(`${name} is not a file of tests/, so no group would run it: ${src_path}`);
    if (!/^(?!(common|crate|self|Self|super|_)$)[A-Za-z_]\w*$/.test(name)) throw new Error(`${name} cannot name the module that a group makes of ${name}.rs. Choose a name that fits in "mod r#<name>;"`);
  }
  return targets.map(({ name }) => name).sort();
}

/**
 * Rust as this script reads it: strings and comments, where nothing is code, then a module that is a file of its own, then a path that goes
 * up to the root of the crate.
 */
const TOKENS = /\b[bc]?r(#*)"[\s\S]*?"\1|'\\?"'|"(?:[^"\\]|\\[\s\S])*"|\/\/.*|\/\*[\s\S]*?\*\/|(?:#\[path = "(?<path>[^"]+)"\]\s+)?(?:\bpub(?:\([^):]+\))?\s+)?\bmod\s+(?:r#)?(?<module>\w+);|(?<up>\bcrate::|(?:\bsuper::)+)(?<next>\w*)/g;
const tokens = text => [...text.matchAll(TOKENS)].map(({ groups }) => groups);

/** The files that a file of `tests/` loads, each with its module name. Only `common`, which every group has, can do without `#[path]`. */
export function modules(file, text) {
  return tokens(text).filter(({ module }) => module).flatMap(({ path, module }) => {
    const loaded = join(dirname(file), path ?? module);
    if (!path && loaded === 'common') return [];
    if (!path || loaded.startsWith('..')) throw new Error(`${file} declares mod ${module} without the path of a file of tests/, so no group could load it. Write #[path = "..."] just above it`);
    return [{ loaded, module }];
  });
}

/** What a file names in the root of the test that loads it: the word after `crate::`, or after enough `super::` to get there. */
function namesInRoot(file, read, depth = 1) {
  const text = read(file);
  const named = tokens(text).filter(({ up }) => up === 'crate::' || up?.length >= depth * 'super::'.length).map(({ next }) => next);
  return [...named, ...modules(file, text).flatMap(({ loaded }) => namesInRoot(loaded, read, depth + 1))];
}

/**
 * The files of `tests/common` that a group compiles once, each with the module name that most tests give it. What such a helper names in the
 * root of its tests has to be the same in the group: `common`, or another shared helper. In doubt it is not shared, and each test compiles
 * its own, as it does alone.
 */
export function sharedHelpers(names, read) {
  const uses = new Map();
  for (const name of names) {
    const root = modules(`${name}.rs`, read(`${name}.rs`));
    for (const { loaded, module } of root) if (dirname(loaded) === 'common') uses.set(loaded, [...(uses.get(loaded) ?? []), { module, root }]);
  }
  const shared = new Map();
  for (const [file, list] of [...uses].sort(([, a], [, b]) => b.length - a.length)) {
    const times = ({ module }) => list.filter(other => other.module === module).length;
    const usual = list.reduce((best, use) => (times(use) > times(best) ? use : best));
    if (times(usual) > 1 && !['common', ...names, ...shared.values()].includes(usual.module)) shared.set(file, usual.module);
  }
  const inGroup = (name, root) => {
    const own = root.find(({ module }) => module === name);
    return own ? shared.get(own.loaded) === name : name === 'common';
  };
  const needsItsTest = file => namesInRoot(file, read).some(name => !uses.get(file).every(({ root }) => inGroup(name, root)));
  for (let file; (file = [...shared.keys()].find(needsItsTest)); ) shared.delete(file);
  return shared;
}

/**
 * A file as the test `name` loads it in a group, where the root of a test is its own module: `crate::` becomes `crate::r#<name>::`. `r#` lets
 * the test have the name of a keyword. `load` gives the new path of a module.
 */
export function rooted(text, name, load = path => path) {
  return text.replaceAll(TOKENS, (found, ...match) => {
    const { path, up, next } = match.at(-1);
    if (path) return found.replace(path, load(path));
    return up === 'crate::' ? `crate::r#${name}::${next}` : found;
  });
}

/** Every file in exactly one group, the largest placed first: a crate compiles on one core. */
export function groups(sizes, count) {
  const loads = Array.from({ length: Math.min(count, sizes.length) }, () => ({ names: [], bytes: 0 }));
  for (const { name, bytes } of sizes.toSorted((a, b) => b.bytes - a.bytes)) {
    const lightest = loads.reduce((least, load) => (load.bytes < least.bytes ? load : least));
    lightest.names.push(name);
    lightest.bytes += bytes;
  }
  return loads.map(({ names }) => names.sort());
}

/**
 * Writes `count` test targets that hold the files of `tests/` as modules, and returns their names. The modules come from a copy of
 * `tests/`: a helper that the root of a test shares only re-exports the one of the target, and any other file has a copy per test that loads
 * it. A file that `#[path]` names finds its own modules beside itself, as the root of a crate does. What a group would skip in silence is
 * refused here. Two tests can still clash, for example when both implement a trait for the type of a helper: that does not compile.
 */
export function writeGroups(root, count) {
  const tests = join(root, 'crates/fleet/tests');
  const copy = join(root, 'crates/fleet', GROUP);
  for (const file of readdirSync(tests).filter(file => GENERATED.test(file.replace(/\.rs$/, '')))) rmSync(join(tests, file));
  rmSync(copy, { recursive: true, force: true });

  const read = file => readFileSync(join(tests, file), 'utf8');
  // In a group, a test's name starts with its file: `--exact` with the short name matches nothing, and libtest then passes.
  const exact = readdirSync(tests, { recursive: true }).filter(file => file.endsWith('.rs') && file !== join('common', 'again.rs'))
    .find(file => /--exact(?![-\w])/.test(read(file)));
  if (exact) throw new Error(`${exact} says --exact, which could run no test in CI and pass. Take the arguments from common/again.rs, which gives the whole name`);

  const names = testFiles(root);
  const helpers = sharedHelpers(names, read);
  cpSync(tests, copy, { recursive: true });
  for (const [file, module] of [['common/mod.rs', 'common'], ...helpers]) writeFileSync(join(copy, file), `#[allow(unused_imports)]\npub use crate::${module}::*;\n`);
  const own = (path, name) => `${path.replace(/\.rs$/, '')}.${name}.rs`;
  const write = (file, name, as) => {
    const text = read(file);
    const shares = loaded => file === as && helpers.has(loaded);
    for (const { loaded } of modules(file, text)) if (!shares(loaded)) write(loaded, name, own(loaded, name));
    writeFileSync(join(copy, as), rooted(text, name, path => (shares(join(dirname(file), path)) ? path : own(path, name))));
  };
  for (const name of names) write(`${name}.rs`, name, `${name}.rs`);

  const bytes = path => (statSync(path).isDirectory() ? readdirSync(path).reduce((sum, entry) => sum + bytes(join(path, entry)), 0) : statSync(path).size);
  const folders = new Set(readdirSync(tests, { withFileTypes: true }).filter(entry => entry.isDirectory()).map(entry => entry.name));
  const sizes = names.map(name => ({ name, bytes: bytes(join(tests, `${name}.rs`)) + (folders.has(name) ? bytes(join(tests, name)) : 0) }));
  return groups(sizes, count).map((group, index) => {
    const target = `${GROUP}_${index + 1}`;
    const lines = [
      'mod common;',
      ...[...helpers].map(([file, module]) => `#[path = "${file}"]\nmod ${module};`),
      ...group.map(name => `#[path = "../${GROUP}/${name}.rs"]\nmod r#${name};`),
    ];
    writeFileSync(join(tests, `${target}.rs`), `${lines.join('\n')}\n`);
    return target;
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const count = Number(process.argv[2]);
  if (!Number.isInteger(count) || count < 1) {
    console.error('test-crates: name how many crates hold the integration tests, one per core: node scripts/test-crates.mjs 4');
    process.exit(1);
  }
  const targets = writeGroups(fileURLToPath(new URL('..', import.meta.url)), count);
  console.log(['--lib', '--bins', ...targets.flatMap(target => ['--test', target])].join(' '));
}
