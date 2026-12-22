// Dedicated JSON-lines hc connect fixture. stdin EOF owns its lifetime.
const fs = require('node:fs');
const readline = require('node:readline');
const root = process.env.FAKE_HC_ROOT;
const log = (event) => fs.appendFileSync(`${root}/events`, `${JSON.stringify(event)}\n`);
log({ spawn: process.pid });
let sequence = 0;
let previous;
let output = Promise.resolve();
let inputEnded = false;
let pendingReplies = 0;
const keepAlive = setInterval(() => {}, 1000);
const finish = () => {
  if (inputEnded && pendingReplies === 0) output.then(() => {
    clearInterval(keepAlive);
    process.stdout.end(() => process.exit(0));
  });
};
const emit = (text, fragmented) => {
  output = output.then(async () => {
    if (!fragmented) {
      process.stdout.write(text);
      return;
    }
    for (let i = 0; i < text.length; i += 7) {
      process.stdout.write(text.slice(i, i + 7));
      if (i === 0) {
        log({ fragment: JSON.parse(text).id });
        while (fragmented === 'hold' && !fs.existsSync(`${root}/release`)) {
          await new Promise((resolve) => setTimeout(resolve, 1));
        }
      }
      await new Promise((resolve) => setTimeout(resolve, 1));
    }
  });
};
process.stdout.on('error', () => process.exit(0));
process.stdin.on('end', () => {
  inputEnded = true;
  finish();
  // A dead test owner cannot leave a delayed/mute fixture behind.
  setTimeout(() => process.exit(0), 1000).unref();
});
readline.createInterface({ input: process.stdin }).on('line', (line) => {
  const request = JSON.parse(line);
  log({ pid: process.pid, request });
  const key = request.params.labels?.['fleet.workspace'] ?? 'status';
  const mode = fs.existsSync(`${root}/mode`) ? fs.readFileSync(`${root}/mode`, 'utf8') : '';
  if (mode === 'mute' || key === 'mute') return;
  if (mode === 'eof') return process.exit(0);
  if (mode === 'eof-cause') {
    // More than a pipe buffer: stdout closes only after stderr was drained.
    return process.stderr.write('fixture-cause: '.repeat(8192), () => {
      process.stdout.end();
      setTimeout(() => process.exit(7), 1000);
    });
  }

  if (mode === 'noisy') return emit('not json\n', false);
  if (mode === 'whitespace-flood') return emit('\n'.repeat(16 * 1024 * 1024 + 1), false);
  if (mode === 'oversized') return emit('x'.repeat(16 * 1024 * 1024 + 1), false);
  if (mode === 'stderr-flood') {
    process.stderr.write('x'.repeat(16 * 1024 * 1024 + 1));
    return;
  }
  if (mode === 'stderr') process.stderr.write('diagnostic'.repeat(8192));
  if (mode === 'rpc-error') return emit(JSON.stringify({ jsonrpc: '2.0', id: request.id, error: { code: -1, message: 'terminal not found', data: { kind: 'not_found' } } }) + '\n', false);
  // Reads and writes use two connections, so the running agent is a file.
  if (request.method === 'terminal.send' || request.params.argv) fs.writeFileSync(`${root}/agent`, String(Date.now()));
  const agent = fs.existsSync(`${root}/agent`) && { status: { state: 'idle' }, status_ms: Number(fs.readFileSync(`${root}/agent`, 'utf8')) };
  const front = agent ? { ...agent, foreground: { pid: 43, name: 'node' } } : { foreground: { pid: 42, name: 'zsh' } };
  const result = request.method === 'terminal.list'
    ? { terminals: [{ address: key, state: 'live', labels: { 'fleet.workspace': key } }] }
    : request.method === 'terminal.get'
      ? { address: request.params.terminal, state: 'live', pid: 42, ...front }
      : request.method === 'terminal.run'
        ? { address: 't1' }
        : {};
  const reply = JSON.stringify({ jsonrpc: '2.0', id: request.id, result, ...(mode === 'stdout-drip' ? { padding: 'x'.repeat(512 * 1024) } : {}) }) + '\n';
  if (mode === 'wrong-id') return emit(JSON.stringify({ jsonrpc: '2.0', id: null, result }) + '\n', false);
  if (mode === 'late-old-id' && previous !== undefined) {
    emit(JSON.stringify({ jsonrpc: '2.0', id: previous, result: { terminals: [] } }) + '\n', false);
  }
  previous = request.id;
  const delay = key.startsWith('delay-') ? Number(key.slice(6)) : mode === 'reverse' ? (++sequence === 1 ? 100 : 1) : 0;
  pendingReplies++;
  setTimeout(() => {
    emit(reply, mode === 'fragment-held' ? 'hold' : mode === 'fragmented');
    output.then(() => { pendingReplies--; finish(); });
  }, delay);
});
