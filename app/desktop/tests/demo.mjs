// A local-only, synthetic protocol peer. It never launches a Fleet worker.
import { createServer } from 'node:net';
import { mkdtempSync, rmSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { once } from 'node:events';
import { parseArgs } from 'node:util';

import { contacts } from './activity.ts';
import { scenario, dialogue } from './scenario.ts';

// `--app <path>` opens a packaged window against the same simulated daemon.
const {
  values: { app: binary, check, missions },
} = parseArgs({ options: { app: { type: 'string' }, check: { type: 'boolean' }, missions: { type: 'boolean' } } });
if (binary && check) throw new Error('--check runs the probe. Drop --app.');

const { state, page, snapshot, reviews } = scenario(Date.now());
const chat = dialogue();
const methods = [
  'conversation',
  'advice',
  'agent-change',
  'agent-history',
  'agent-message',
  'approve-advice',
  'operation',
  'message',
  'watch',
  'read',
  'decision',
  'answer',
  'ticket',
  'plan',
  'personal',
  'proof',
  'proof-file',
  'review',
];
let pid = 42;
const dir = mkdtempSync('/tmp/fleet-demo-');
const socket = dir + '/fleet.sock';
const server = createServer((client) => {
  client.on('error', () => client.destroy());
  createInterface({ input: client }).on('line', (line) => {
    const { id, method, params } = JSON.parse(line);
    const board = chat.decisions.adapt(snapshot(params));
    if (board.prs?.groups?.[0]?.items?.[0]) board.prs.groups[0].items[0].head = 'a'.repeat(40);
    if (missions) {
      contacts(board);
      board.desktop.missions[0].root = 'Navigation';
    }
    const results = {
      hello: {
        protocol: 1,
        methods: {
          ...Object.fromEntries(methods.map((m) => ['desktop-' + m, 'owner-terminal'])),
          board: 'any',
          status: 'public',
          'desktop-snapshot': 'any',
          'desktop-feed': 'any',
          'desktop-reviews': 'any',
          jump: 'owner',
        },
      },
      status: { pid, paused: false },
      'desktop-snapshot': { ...board, daemon: { pid } },
      'desktop-feed': method === 'desktop-feed' ? page(params) : null,
      'desktop-reviews': reviews(),
    };
    const name = method.replace('desktop-', '');
    if (method === 'jump' || methods.includes(name)) {
      const result = chat.handle({ [name]: params });
      client.write(
        JSON.stringify(
          typeof result === 'string' ? { id, ok: false, code: 'invalid' } : { id, ok: true, result },
        ) + '\n',
      );
      return;
    }
    if (!Object.hasOwn(results, method)) throw new Error('Unexpected request');
    client.write(JSON.stringify({ id, ok: true, result: results[method] }) + '\n');
  });
});

server.listen(socket);
await once(server, 'listening');
console.log('Synthetic demo. Press Enter to disconnect, Enter again to restart. Close Fleet to exit.');
const keys = createInterface({ input: process.stdin });
keys.on('line', (line) => {
  if (['working', 'decision', 'obsolete', 'checks', 'unavailable', 'updated', 'merged'].includes(line)) {
    chat.proofs.follow(line);
    console.log('Simulated follow-up', line);
    return;
  }
  if (['lost', 'unknown', 'found', 'refused'].includes(line)) {
    const flags = chat.proofs.sending;
    flags.lost = line === 'lost';
    flags.unknown = line === 'unknown';
    flags.refused = line === 'refused';
    console.log('Simulated review delivery', line);
    return;
  }
  if (line === 'push') {
    chat.proofs.push();
    console.log('Simulated push');
    return;
  }
  if (['replace', 'outside', 'withdraw'].includes(line)) {
    chat.decisions.flags.change = line;
    console.log('Decision updated', line);
    return;
  }
  if (server.listening) {
    server.close();
    console.log('Disconnected');
  } else {
    pid++;
    state.latest += 47;
    for (const w of chat.watches) {
      w.checked = Date.now();
      if (w.label === 'Zendesk') w.state = 'missing';
      if (
        w.label === 'MCP' &&
        chat.state.quiet &&
        w.deadline &&
        w.deadline > w.checked &&
        w.deadline - w.checked <= 3600000
      )
        w.alert = 'sent';
    }
    state.done = 1;
    server.listen(socket);
    console.log('Restarted');
  }
});
const app = spawn(
  binary ?? 'src-tauri/target/debug/' + (check ? 'probe' : 'fleet-desktop'),
  check ? ['local', '--check-demo'] : [],
  {
    env: { ...process.env, FLEET_SOCKET: socket, FLEET_DESKTOP_DEMO: '1' },
    stdio: ['ignore', 'inherit', 'inherit'],
  },
);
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
