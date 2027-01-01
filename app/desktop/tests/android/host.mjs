import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import { DatabaseSync } from 'node:sqlite';
import { png } from './picture.mjs';
import { until } from './phone.mjs';

/** The tailnet of the runner: this address is on its loopback, and this name in its hosts. */
const [NAME, ADDRESS] = ['tower.fleet-test.internal', '100.100.1.1'];

const later = (minutes) => new Date(Date.now() + minutes * 60_000).toISOString();

/** The real Fleet, in the home of the user that the sshd of the system lets in. */
export class Host {
  constructor(bin, out) {
    const home = os.homedir();
    const [data, config, stand] = [`${home}/.local/share/fleet`, `${home}/.config/fleet`, `${home}/stand-in`];
    for (const dir of [data, `${config}/agents`, stand]) fs.mkdirSync(dir, { recursive: true });
    const status = { Self: { DNSName: `${NAME}.`, TailscaleIPs: [ADDRESS] } };
    fs.writeFileSync(`${stand}/tailscale`, `#!/bin/sh\necho '${JSON.stringify(status)}'\n`, { mode: 0o755 });
    fs.writeFileSync(`${config}/fleet.toml`, 'timezone = "UTC"\n[binaries]\nherdr = "/usr/bin/false"\nclaude = "/usr/bin/false"\n');
    fs.writeFileSync(`${config}/agents/chief-of-staff.md`, '---\nharness: { kind: claude, model: none }\n---\nNobody calls you here.\n');
    Object.assign(this, { bin, out, data });
    this.env = { HOME: home, PATH: `${stand}:/usr/bin:/bin`, LANG: 'C.UTF-8', TERM: 'xterm-256color' };
  }

  async start() {
    const log = fs.openSync(`${this.out}/daemon.log`, 'a');
    this.daemon = spawn(`${this.bin}/fleet-daemon`, [], { env: this.env, stdio: ['ignore', log, log] });
    await until('the daemon', () => this.fleet('status'), 30_000);
  }

  async stop() {
    this.daemon.kill();
    await once(this.daemon, 'exit');
  }

  fleet(...args) {
    const { status, stdout, stderr } = spawnSync(`${this.bin}/fleet`, args, { env: this.env, encoding: 'utf8', timeout: 30_000 });
    if (status !== 0) throw new Error(`fleet ${args.join(' ')}: ${stderr}`);
    return stdout.trim();
  }

  database(use) {
    const db = new DatabaseSync(`${this.data}/fleet.sqlite`);
    try {
      db.exec('PRAGMA busy_timeout = 2000');
      return use(db);
    } finally {
      db.close();
    }
  }

  /** Proposals that wait for the owner. No agent runs here, so their rows are written by hand. */
  propose(...ids) {
    this.database((db) => {
      const { run } = db.prepare('SELECT max(id) AS run FROM daemon_runs').get();
      db.prepare("INSERT INTO sessions (id, run_id, kind, harness, started_at) VALUES ('s', ?, 'one-shot', 'claude', ?)").run(run, later(-60));
      const add = db.prepare(`INSERT INTO proposals
        (id, agent, project, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at, decider_at)
        VALUES (?, 'chief-of-staff', 'api', 'c', ?, 's', 'fleet.remember', ?, 'A line to keep', '[]', 'pending', ?, ?, ?)`);
      for (const id of ids) add.run(id, id, JSON.stringify({ scope: 'project', owner: 'api', text: id }), later(-1), later(60), later(-1));
    });
  }

  status(id) {
    return this.database((db) => db.prepare('SELECT status FROM proposals WHERE id = ?').get(id)).status;
  }

  /** Ends the connections of the phone, which it would use again without its key. */
  cut() {
    spawnSync('pkill', ['-f', '^sshd: .*@notty']);
  }

  /** The lines that let a phone in. */
  phones() {
    return fs.readFileSync(`${this.env.HOME}/.ssh/authorized_keys`, 'utf8').match(/fleet-phone:\S+/g) ?? [];
  }
}

/** `fleet phone pair` in a terminal. Fleet takes the place of the shell, so it gets the keys that stop it. */
export class Pairing {
  screen = '';

  constructor({ bin, env }) {
    this.process = spawn('script', ['-qec', `stty cols 100; exec ${bin}/fleet phone pair`, '/dev/null'], { env });
    this.process.stdout.setEncoding('utf8').on('data', (text) => (this.screen += text));
    this.ended = once(this.process, 'exit');
  }

  read(what, pattern) {
    return until(what, () => pattern.exec(this.screen)?.[1], 30_000);
  }

  code() {
    return this.read('the code', /(fleet-phone:1:[\w-]+)\s/);
  }

  /** The six digits, once a phone asks to pair. */
  check() {
    return this.read('the number to compare', /asks to pair:.*\s+(\d{6})\s/);
  }

  answer(word) {
    this.process.stdin.write(`${word}\n`);
    return this.ended;
  }

  /** The code that the terminal draws, half a block for each module, in front of the camera of the emulator. */
  show(picture) {
    const rows = this.screen.split('\n').flatMap((line) => {
      const blocks = [...(/\x1b\[[\d;]+m([ █▀▄]+)\x1b/.exec(line)?.[1] ?? '')];
      return blocks.length ? [blocks.map((c) => '█▀'.includes(c)), blocks.map((c) => '█▄'.includes(c))] : [];
    });
    fs.writeFileSync(picture, png(rows, [1440, 1080], 5, [305, 540]));
  }
}
