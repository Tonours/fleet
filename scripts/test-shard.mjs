import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

/** Seconds on the hosted macOS runner. They balance the shards; a stale value costs time, never a test. */
const SECONDS = {
  slack: 210,
  linear: 207,
  storage: 87,
  ahead: 64,
  prs: 63,
  control: 62,
  thread_resolve: 51,
  exchange: 43,
  pane: 38,
  threads: 35,
  thread_prune: 34,
  interruptions: 32,
  thread_wake: 28,
  cli: 27,
  thread_handover: 26,
  thread_rotate: 22,
  thread_questions: 22,
  watchdog: 22,
  thread_queue: 21,
  thread_relay: 19,
  recap: 19,
  reviews: 18,
  routines: 17,
  thread_sleep: 17,
  board: 16,
  ticks: 15,
  service: 15,
  thread_specialist: 15,
  config_files: 14,
  jobs: 14,
  daemon: 14,
  decisions: 14,
  pane_observation: 14,
  thread_failed: 12,
  thread_steps: 12,
  thread_setup: 12,
  health: 11,
  hc_connection: 11,
  proposals: 11,
  asks: 11,
  notifications: 10,
  thread_review: 10,
};
const UNKNOWN_SECONDS = 3;
/** Building and linking one more test binary. */
const LINK_SECONDS = 1;
/** The library and the binaries. The lint job builds every example and runs the doc tests. */
const CRATE = { args: ['--lib', '--bins'], seconds: 37 };

/** Cargo's flag for each kind of target that --lib and --bins leave out. */
const FLAGS = { test: '--test', example: '--example', bench: '--bench' };

/** The features Cargo turns on by itself: `default` and what it leads to. */
function defaultFeatures(features) {
  const on = new Set(['default']);
  for (const name of on) for (const next of features[name] ?? []) on.add(next);
  return on;
}

/** What `cargo test` runs besides the library and the binaries, as Cargo itself lists it. */
export function testTargets(root) {
  const args = ['metadata', '--no-deps', '--locked', '--format-version', '1'];
  const { packages } = JSON.parse(execFileSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 26 }));
  return packages
    .flatMap(({ features, targets }) => {
      const on = defaultFeatures(features);
      return targets.filter(({ name, 'required-features': required = [] }) => {
        const foreign = required.find(feature => feature.includes('/'));
        // Skipping it could hide a test that `cargo test` runs.
        if (foreign) throw new Error(`${name} requires ${foreign}, a feature of a dependency, which this script cannot resolve. Name a feature of the package in required-features`);
        return required.every(feature => on.has(feature));
      });
    })
    .filter(({ kind, test }) => test && FLAGS[kind[0]])
    .map(({ kind, name }) => ({ flag: FLAGS[kind[0]], name }))
    .sort((a, b) => (a.name < b.name ? -1 : 1));
}

/** The cargo arguments of each shard: every target in exactly one, the longest placed first. */
export function shards(targets, count) {
  const work = [CRATE, ...targets.map(({ flag, name }) => ({ args: [flag, name], seconds: (SECONDS[name] ?? UNKNOWN_SECONDS) + LINK_SECONDS }))]
    .sort((a, b) => b.seconds - a.seconds);
  const loads = Array.from({ length: count }, () => ({ args: [], seconds: 0 }));
  for (const { args, seconds } of work) {
    const lightest = loads.reduce((least, load) => (load.seconds < least.seconds ? load : least));
    lightest.args.push(...args);
    lightest.seconds += seconds;
  }
  // Without a target, `cargo test` would run the whole suite and hide the mistake.
  if (loads.some(({ args }) => !args.length)) throw new Error(`${work.length} groups of tests cannot fill ${count} shards`);
  return loads.map(load => load.args);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [shard, count] = process.argv.slice(2).map(Number);
  if (!Number.isInteger(shard) || !Number.isInteger(count) || shard < 1 || shard > count) {
    console.error('test-shard: name a shard and their number: node scripts/test-shard.mjs 1 3');
    process.exit(1);
  }
  console.log(shards(testTargets(fileURLToPath(new URL('..', import.meta.url))), count)[shard - 1].join(' '));
}
