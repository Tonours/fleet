import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The test targets that this script writes, and the folder that holds a copy of `tests/` for their modules. */
const GROUP = 'suite';
/** Their first line, and the one of the folder's `common/mod.rs`: the script deletes nothing without it. */
const MARK = '// Written by scripts/test-crates.mjs, which deletes it when it runs again.\n';
const written = path => existsSync(path) && readFileSync(path, 'utf8').startsWith(MARK);
/** The one file that tests load without `#[path]`, with `mod common;`. It is the same for all of them, so a group compiles it once. */
const COMMON = join('common', 'mod.rs');

/** The integration tests that Cargo itself finds: the name of each file of `tests/`. Cargo gives `test: false` to a benchmark. */
export function testFiles(root) {
  const args = ['metadata', '--no-deps', '--locked', '--format-version', '1'];
  const { packages } = JSON.parse(execFileSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 26 }));
  const targets = packages.flatMap(({ targets }) => targets)
    .filter(({ kind, src_path, test }) => test && kind[0] !== 'lib' && kind[0] !== 'bin' && !written(src_path));
  for (const { kind, name, src_path, 'required-features': features } of targets) {
    if (features?.length) throw new Error(`${name} has required-features, which only Cargo can resolve. Gate its content with #![cfg(feature = "...")] instead`);
    if (kind[0] !== 'test' || !src_path.endsWith(`/crates/fleet/tests/${name}.rs`)) throw new Error(`${name} is not a file of crates/fleet/tests, so no group would run it: ${src_path}`);
    if (!/^(?!(common|crate|self|Self|super|_)$)[A-Za-z_]\w*$/.test(name)) throw new Error(`${name} cannot name the module that a group makes of ${name}.rs. Choose a name that fits in "mod r#<name>;"`);
    if (new RegExp(`^${GROUP}_\\d+$`).test(name)) throw new Error(`${name}.rs has the name of a file that this script writes. Choose another one`);
  }
  return targets.map(({ name }) => name).sort();
}

/** Rust as this script reads it. */
const TOKENS = new RegExp([
  // Strings and comments, where nothing is code.
  /\b[bc]?r(#*)"[\s\S]*?"\1/, /'\\?"'/, /"(?:[^"\\]|\\[\s\S])*"/, /\/\/.*/, /\/\*[\s\S]*?\*\//,
  // #[path = "a.rs"] pub(crate) mod a;
  /(?:#\[path = "(?<path>[^"]+)"\]\s+)?(?:\bpub(?:\([^):]+\))?\s+)?\bmod\s+(?:r#)?(?<module>\w+);/,
  // The start of crate::a, and of use crate as a;
  /(?<crate>\bcrate)(?=::|\s+as\b)/,
].map(({ source }) => source).join('|'), 'g');

/** The files that a file of `tests/` loads, without `common`. */
export function modules(file, text) {
  return [...text.matchAll(TOKENS)].filter(({ groups: { module } }) => module).map(({ groups: { path, module } }) => {
    const loaded = join(dirname(file), path ?? join(module, 'mod.rs'));
    if (loaded.startsWith('..') || (!path && loaded !== COMMON)) throw new Error(`${file} declares mod ${module} without the path of a file of tests/, so no group could load it. Write #[path = "..."] just above it`);
    return loaded;
  }).filter(loaded => loaded !== COMMON);
}

/**
 * A file as the test `name` loads it in a group, where the root of a test is its own module: `crate::` becomes `crate::r#<name>::`. `r#` lets
 * the test have the name of a keyword. `load` gives the new path of a module.
 */
export function rooted(text, name, load = path => path) {
  return text.replaceAll(TOKENS, (found, ...match) => {
    const { path, crate } = match.at(-1);
    if (crate) return `crate::r#${name}`;
    return path ? found.replace(`"${path}"`, () => `"${load(path)}"`) : found;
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
 * Writes `count` test targets that hold the files of `tests/` as modules, and returns their names. The modules come from a copy of `tests/`,
 * where `common` only re-exports the one of the target, and each test has its own copy of the other files that it loads: they mean there what
 * they mean when it runs alone. A file that `#[path]` names finds its own modules beside itself, as the root of a crate does. What a group
 * would skip in silence is refused here.
 */
export function writeGroups(root, count) {
  const tests = join(root, 'crates/fleet/tests');
  const copy = join(root, 'crates/fleet', GROUP);
  if (existsSync(copy) && !written(join(copy, COMMON))) throw new Error(`${copy} is not a folder that this script wrote. Move it: the script puts its own there`);
  rmSync(copy, { recursive: true, force: true });
  for (const entry of readdirSync(tests, { withFileTypes: true })) if (entry.isFile() && written(join(tests, entry.name))) rmSync(join(tests, entry.name));

  const read = file => readFileSync(join(tests, file), 'utf8');
  // In a group, a test's name starts with its file: `--exact` with the short name matches nothing, and libtest then passes.
  const exact = readdirSync(tests, { recursive: true }).filter(file => file.endsWith('.rs') && file !== join('common', 'again.rs'))
    .find(file => /--exact(?![-\w])/.test(read(file)));
  if (exact) throw new Error(`${exact} says --exact, which could run no test in CI and pass. Take the arguments from common/again.rs, which gives the whole name`);

  const names = testFiles(root);
  mkdirSync(join(copy, dirname(COMMON)), { recursive: true });
  writeFileSync(join(copy, COMMON), `${MARK}#[allow(unused_imports)]\npub use crate::common::*;\n`);
  cpSync(tests, copy, { recursive: true, force: false });
  const own = (path, name) => `${path.replace(/\.rs$/, '')}.${name}.rs`;
  const write = (file, name, as) => {
    const text = read(file);
    for (const loaded of modules(file, text)) write(loaded, name, own(loaded, name));
    writeFileSync(join(copy, as), rooted(text, name, path => (join(dirname(file), path) === COMMON ? path : own(path, name))));
  };
  for (const name of names) write(`${name}.rs`, name, `${name}.rs`);

  const bytes = path => (statSync(path).isDirectory() ? readdirSync(path).reduce((sum, entry) => sum + bytes(join(path, entry)), 0) : statSync(path).size);
  const folders = new Set(readdirSync(tests, { withFileTypes: true }).filter(entry => entry.isDirectory()).map(entry => entry.name));
  const sizes = names.map(name => ({ name, bytes: bytes(join(tests, `${name}.rs`)) + (folders.has(name) ? bytes(join(tests, name)) : 0) }));
  return groups(sizes, count).map((group, index) => {
    const target = `${GROUP}_${index + 1}`;
    const lines = ['mod common;', ...group.map(name => `#[path = "../${GROUP}/${name}.rs"]\nmod r#${name};`)];
    writeFileSync(join(tests, `${target}.rs`), `${MARK}${lines.join('\n')}\n`);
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
