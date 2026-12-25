import { execFileSync } from 'node:child_process';
import { cpSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The test targets that this script writes, and the folder that holds a copy of `tests/` for their modules. */
const GROUP = 'suite';
const GENERATED = new RegExp(`^${GROUP}_\\d+$`);

/** The integration tests that Cargo itself finds: the name of each file of `tests/`. Cargo gives `test: false` to a benchmark. */
export function testFiles(root) {
  if (/^\s*\[\[\s*test\s*\]\]/m.test(readFileSync(join(root, 'crates/fleet/Cargo.toml'), 'utf8'))) {
    throw new Error('crates/fleet/Cargo.toml has a [[test]] table. A group ignores its settings, and with harness = false it would run no test and pass. Remove the table, and gate the file with #![cfg(feature = "...")] if it needs a feature');
  }
  const args = ['metadata', '--no-deps', '--locked', '--format-version', '1'];
  const { packages } = JSON.parse(execFileSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 26 }));
  const targets = packages.flatMap(({ targets }) => targets)
    .filter(({ kind, name, test }) => test && kind[0] !== 'lib' && kind[0] !== 'bin' && !GENERATED.test(name));
  for (const { kind, name, src_path } of targets) {
    if (kind[0] !== 'test' || !src_path.endsWith(`/tests/${name}.rs`)) throw new Error(`${name} is not a file of tests/, so no group would run it: ${src_path}`);
    if (!/^(?!(crate|self|Self|super|_)$)[A-Za-z_]\w*$/.test(name)) throw new Error(`${name} cannot name the module that a group makes of ${name}.rs. Choose a name that fits in "mod r#<name>;"`);
  }
  return targets.map(({ name }) => name).sort();
}

/**
 * In a group, a test's name starts with its file: `--exact` with the short name matches nothing, and libtest then passes. A function that says
 * `--exact` has to build the name from `module_path!()`.
 */
export function refuseExactNames(file, text) {
  if (text.split(/\bfn (?=\w)/).some(body => body.includes('--exact') && !body.includes('module_path!()'))) {
    throw new Error(`${file} starts its own binary again with --exact, which would run no test in CI and pass. Leave --exact out: the name alone finds the test`);
  }
}

/** The files of `tests/common` that several tests load, each with the module name they all give it. */
export function sharedHelpers(texts) {
  const names = new Map();
  for (const text of texts) {
    for (const [, helper, name] of text.matchAll(/^#\[path = "common\/([a-z_]+)\.rs"\]\nmod ([a-z_]+);$/gm)) {
      names.set(helper, [...(names.get(helper) ?? []), name]);
    }
  }
  const usual = list => list.reduce((best, name) => (count(list, name) > count(list, best) ? name : best));
  const count = (list, name) => list.filter(other => other === name).length;
  return new Map([...names].map(([helper, list]) => [helper, usual(list)]).filter(([helper, name]) => count(names.get(helper), name) > 1));
}

/** The test files that load each file of `tests/`, themselves included. */
export function owners(names, read) {
  const found = new Map();
  const visit = (file, name) => {
    found.set(file, new Set([...(found.get(file) ?? []), name]));
    for (const [, path] of read(file).matchAll(/^\s*#\[path = "([^"]+\.rs)"\]\s+mod /gm)) visit(join(dirname(file), path), name);
  };
  for (const name of names) visit(`${name}.rs`, name);
  return found;
}

/**
 * In a group, the root of a test file is its own module: `crate::` becomes `crate::r#<file>::`, except in strings, in
 * comments and before `common`, which every root has. `r#` lets the file have the name of a keyword.
 */
export function rooted(text, names) {
  const pattern = /\b[bc]?r(#*)"[\s\S]*?"\1|'\\?"'|"(?:[^"\\]|\\[\s\S])*"|\/\/.*|\/\*[\s\S]*?\*\/|\bcrate::(\w*)/g;
  return text.replaceAll(pattern, (found, _, next) => {
    if (next === undefined || next === 'common') return found;
    if (names.length !== 1) throw new Error(`${names.join(' and ')} load the same file, so its ${found} has no single meaning in a group. Name it with super:: instead`);
    return found.replace('crate::', `crate::r#${names[0]}::`);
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
 * Writes `count` test targets that hold the files of `tests/` as modules, and returns their names. The modules come from
 * a copy of `tests/` whose shared helpers only re-export those of the target, so each target compiles them once. A file
 * that `#[path]` names finds its own modules beside itself, as the root of a crate does.
 */
export function writeGroups(root, count) {
  const tests = join(root, 'crates/fleet/tests');
  const copy = join(root, 'crates/fleet', GROUP);
  for (const file of readdirSync(tests).filter(file => GENERATED.test(file.replace(/\.rs$/, '')))) rmSync(join(tests, file));
  rmSync(copy, { recursive: true, force: true });

  const names = testFiles(root);
  const texts = names.map(name => readFileSync(join(tests, `${name}.rs`), 'utf8'));
  const helpers = sharedHelpers(texts);
  const taken = names.find(name => ['common', ...helpers.values()].includes(name));
  if (taken) throw new Error(`${taken}.rs has the name of a module that every group makes of tests/common. Give the file another one`);
  const loaded = owners(names, file => readFileSync(join(tests, file), 'utf8'));
  for (const file of readdirSync(tests, { recursive: true }).filter(file => file.endsWith('.rs'))) refuseExactNames(file, readFileSync(join(tests, file), 'utf8'));
  cpSync(tests, copy, { recursive: true });
  const stubs = new Map([['mod', 'common'], ...helpers].map(([helper, name]) => [`common/${helper}.rs`, `#[allow(unused_imports)]\npub use crate::${name}::*;\n`]));
  for (const [file, by] of [...loaded, ['common/mod.rs', []]]) {
    writeFileSync(join(copy, file), stubs.get(file) ?? rooted(readFileSync(join(copy, file), 'utf8'), [...by]));
  }

  const bytes = path => (statSync(path).isDirectory() ? readdirSync(path).reduce((sum, entry) => sum + bytes(join(path, entry)), 0) : statSync(path).size);
  const folders = new Set(readdirSync(tests, { withFileTypes: true }).filter(entry => entry.isDirectory()).map(entry => entry.name));
  const sizes = names.map(name => ({ name, bytes: bytes(join(tests, `${name}.rs`)) + (folders.has(name) ? bytes(join(tests, name)) : 0) }));
  return groups(sizes, count).map((group, index) => {
    const target = `${GROUP}_${index + 1}`;
    const modules = [
      'mod common;\n#[allow(unused_imports)]\nuse common::*;',
      ...[...helpers].map(([helper, name]) => `#[path = "common/${helper}.rs"]\nmod ${name};`),
      ...group.map(name => `#[path = "../${GROUP}/${name}.rs"]\nmod r#${name};`),
    ];
    writeFileSync(join(tests, `${target}.rs`), `${modules.join('\n')}\n`);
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
