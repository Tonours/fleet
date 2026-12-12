// A local-only, synthetic protocol peer. It never launches a Fleet worker.
import { createServer } from 'node:net';
import { mkdtempSync, rmSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { once } from 'node:events';

import { scenario } from './scenario.ts';

const { state, page, snapshot, reviews } = scenario(Date.now());
let pid = 42;
const dir = mkdtempSync('/tmp/fleet-demo-');
const socket = dir + '/fleet.sock';
const server = createServer(client => {
  client.on('error', () => client.destroy());
  createInterface({ input: client }).on('line', line => {
    const { id, method, params } = JSON.parse(line);
    const results = {
      hello: { protocol: 1, methods: { board: 'any', status: 'public', 'desktop-snapshot': 'any', 'desktop-feed': 'any', 'desktop-reviews': 'any' } },
      status: { pid, paused: false },
      'desktop-snapshot': { ...snapshot(params), daemon: { pid } },
      'desktop-feed': method === 'desktop-feed' ? page(params) : null,
      'desktop-reviews': reviews(),
    };
    if (!Object.hasOwn(results, method)) throw new Error('Unexpected request');
    client.write(JSON.stringify({ id, ok: true, result: results[method] }) + '\n');
  });
});

server.listen(socket);
await once(server, 'listening');
console.log('Synthetic demo. Press Enter to disconnect, Enter again to restart. Close Fleet to exit.');
const keys = createInterface({ input: process.stdin });
keys.on('line', () => {
  if (server.listening) {
    server.close();
    console.log('Disconnected');
  } else {
    pid++;
    state.latest += 47;
    state.done = 1;
    server.listen(socket);
    console.log('Restarted');
  }
});
const check = process.argv.includes('--check');
const app = spawn('src-tauri/target/debug/' + (check ? 'probe' : 'fleet-desktop'),
  check ? ['local', '--check-demo'] : [], {
  env: { ...process.env, FLEET_SOCKET: socket },
  stdio: ['ignore', 'inherit', 'inherit'],
});
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.once(signal, () => app.kill(signal));
}
try {
  const [code] = await once(app, 'exit');
  process.exitCode = code ?? 1;
} finally {
  keys.close();
  process.stdin.pause();
  if (server.listening) server.close();
  rmSync(dir, { recursive: true, force: true });
}
