import { readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/** Seconds on the hosted macOS runner. They balance the shards; a stale value costs time, never a test. */
const SECONDS = {
  linear: 218,
  slack: 172,
  storage: 78,
  control: 64,
  prs: 56,
  ahead: 51,
  exchange: 48,
  thread_resolve: 40,
  interruptions: 38,
  threads: 37,
  pane: 36,
  thread_wake: 35,
  thread_prune: 33,
  cli: 25,
  thread_handover: 23,
  thread_relay: 23,
  watchdog: 21,
  thread_rotate: 20,
};
const UNKNOWN_SECONDS = 6;
/** Everything `cargo test` covers besides tests/*.rs, doc tests aside: cargo runs those alone. */
const CRATE = { args: ['--lib', '--bins', '--examples'], seconds: 43 };

export function testTargets(directory) {
  return readdirSync(directory, { withFileTypes: true })
    .filter(entry => entry.isFile() && entry.name.endsWith('.rs'))
    .map(entry => entry.name.slice(0, -'.rs'.length))
    .sort();
}

/** The cargo arguments of each shard: every target in exactly one, the longest placed first. */
export function shards(targets, count) {
  const work = [CRATE, ...targets.map(name => ({ args: ['--test', name], seconds: SECONDS[name] ?? UNKNOWN_SECONDS }))]
    .sort((a, b) => b.seconds - a.seconds);
  const loads = Array.from({ length: count }, () => ({ args: [], seconds: 0 }));
  for (const { args, seconds } of work) {
    const lightest = loads.reduce((least, load) => (load.seconds < least.seconds ? load : least));
    lightest.args.push(...args);
    lightest.seconds += seconds;
  }
  return loads.map(load => load.args);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [shard, count] = process.argv.slice(2).map(Number);
  if (!Number.isInteger(shard) || !Number.isInteger(count) || shard < 1 || shard > count) {
    console.error('test-shard: name a shard and their number: node scripts/test-shard.mjs 1 3');
    process.exit(1);
  }
  const directory = fileURLToPath(new URL('../crates/fleet/tests', import.meta.url));
  console.log(shards(testTargets(directory), count)[shard - 1].join(' '));
}
