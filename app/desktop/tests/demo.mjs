// A local-only, synthetic protocol peer. It never launches a Fleet worker.
import { createServer } from 'node:net';
import { readFileSync, mkdtempSync, rmSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { once } from 'node:events';

const board = JSON.parse(readFileSync(new URL('./board.json', import.meta.url), 'utf8'));
// Keep relative note times meaningful whenever the demo is launched.
const shift = Date.now() - Date.parse(board.at);
for (const thread of board.threads.items) {
  thread.createdAt = new Date(Date.parse(thread.createdAt) + shift).toISOString();
  thread.noteAt = new Date(Date.parse(thread.noteAt) + shift).toISOString();
}
const dir = mkdtempSync('/tmp/fleet-demo-');
const socket = dir + '/fleet.sock';
const server = createServer(client => {
  client.on('error', () => client.destroy());
  createInterface({ input: client }).on('line', line => {
    const { id, method } = JSON.parse(line);
    const results = {
      hello: { protocol: 1, methods: { board: 'any', status: 'public' } },
      status: { pid: board.daemon.pid, paused: board.paused },
      board: { ...board, at: new Date().toISOString() },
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
    board.daemon.pid++;
    board.threads.items[1].noteAt = new Date().toISOString();
    board.threads.items[1].note = '12 tests sur 12 terminés.';
    server.listen(socket);
    console.log('Restarted');
  }
});
const app = spawn('src-tauri/target/debug/fleet-desktop', {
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
