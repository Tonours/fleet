// The agent of a pane of the fake herdr, and what it starts. The command line
// and the shell of a pane are in tests/common/herdr.rs.
const { spawn, execFile } = require("node:child_process");
const {
	appendFileSync,
	existsSync,
	readFileSync,
	renameSync,
	writeFileSync,
} = require("node:fs");
const { connect } = require("node:net");
const { join } = require("node:path");

const dir = process.env.FAKE_HERDR_DIR;
const WATCHDOG_MS = 500;
const POLL_MS = 20;

function readJson(path, fallback) {
	try {
		return JSON.parse(readFileSync(path, "utf8"));
	} catch {
		return fallback;
	}
}

function writeJson(path, value) {
	const temporary = `${path}.${process.pid}.tmp`;
	writeFileSync(temporary, JSON.stringify(value));
	renameSync(temporary, path);
}

const recordPid = (role, pid) =>
	appendFileSync(join(dir, "pids.jsonl"), `${JSON.stringify({ role, pid })}\n`);

function watchdog(stop = () => process.exit(0)) {
	// The Rust test runner owns this connection, not the short-lived CLI parent.
	// Never reconnect: a replacement process or socket cannot adopt this fixture.
	const owner = connect(join(dir, "owner.sock"));
	owner.on("error", stop);
	owner.on("end", stop);
	setInterval(() => {
		if (!existsSync(dir)) stop();
	}, WATCHDOG_MS);
}

function child(role, args, options = {}) {
	const spawned = spawn(process.execPath, [__filename, role, ...args], {
		stdio: "ignore",
		...options,
	});
	spawned.unref();
	recordPid(role, spawned.pid);
	return spawned;
}

function request(method, done) {
	const socket = connect(process.env.FLEET_SOCKET);
	let buffer = "";
	socket.setEncoding("utf8");
	socket.on("connect", () => socket.write(`${JSON.stringify({ method })}\n`));
	socket.on("data", (chunk) => {
		buffer += chunk;
		const end = buffer.indexOf("\n");
		if (end === -1) return;
		socket.end();
		done(buffer.slice(0, end));
	});
	socket.on("error", (error) => done(JSON.stringify({ error: error.message })));
}

const roles = {
	__agent([pane, start]) {
		// The shell gave us our own group before exec. Include command
		// descendants, which have no watchdog of their own.
		watchdog(() => process.kill(-process.pid, "SIGKILL"));
		agent(pane, JSON.parse(start));
	},
	__request([method]) {
		request(method, (response) => process.stdout.write(response));
	},
	"__orphan-intermediate"([pane, method]) {
		watchdog();
		// The daemon must see this process first, on a busy machine too.
		setTimeout(() => {
			child("__orphan-grandchild", [pane, method, String(process.pid)]);
			process.exit(0);
		}, 1000);
	},
	"__orphan-grandchild"([pane, method, parent]) {
		watchdog();
		const wait = setInterval(() => {
			if (process.ppid === Number(parent)) return;
			clearInterval(wait);
			request(method, (response) =>
				writeJson(join(pane, "orphan.json"), { pid: process.pid, response }),
			);
		}, POLL_MS);
	},
	__hang() {
		watchdog();
	},
	__linger([pane, mode]) {
		watchdog();
		process.on("SIGTERM", () => {
			writeJson(join(pane, "terminating.json"), { pid: process.pid });
			if (mode !== "trap") return;
			request("pause", (response) =>
				setTimeout(() => {
					writeJson(join(pane, "trapped.json"), { response });
					process.exit(0);
				}, 300),
			);
		});
		request("pause", (response) =>
			writeJson(join(pane, "linger.json"), { pid: process.pid, response }),
		);
	},
};

function execute(command, args, done) {
	const running = execFile(command, args, { encoding: "utf8", env: process.env }, (error, stdout, stderr) => {
		done({ status: error ? (Number.isInteger(error.code) ? error.code : null) : 0, stdout, stderr });
	});
	running.stdin?.end();
}

function agent(pane, start) {
	const statusPath = join(pane, "agent.json");
	const screenPath = join(pane, "screen.txt");
	const startMode = readJson(join(dir, "start-mode.json"), {});
	const blocked = startMode.mode === "blocked";
	const self = {
		name: start.name,
		kind: start.kind,
		args: start.args,
		pid: process.pid,
		status: blocked ? "blocked" : "idle",
		seq: 0,
		read: 0,
	};
	const save = () => writeJson(statusPath, self);
	const publish = (line) => appendFileSync(screenPath, `${line}\n`);
	setTimeout(save, startMode.delayMs ?? 0);
	let offset = 0;
	let work;
	let executing = false;
	let operation = 0;
	let dialogOnEsc = false;
	const settle = (status = "idle") => {
		work = undefined;
		self.status = status;
		self.seq++;
		save();
	};
	const inboxPath = join(pane, "inbox.jsonl");
	setInterval(() => {
		if (executing || !existsSync(inboxPath)) return;
		const lines = readFileSync(inboxPath, "utf8").split("\n").filter(Boolean);
		for (const line of lines.slice(offset)) {
			if (executing) break;
			self.read = ++offset;
			const message = JSON.parse(line);
			if (message.key === "esc" && work) {
				clearTimeout(work);
				operation++;
				publish(dialogOnEsc ? "dialog" : "interrupted");
				settle(dialogOnEsc ? "blocked" : "idle");
			} else if (message.prompt !== undefined && stalls(message.prompt)) {
				publish("reset");
			} else if (message.prompt !== undefined) {
				self.status = "working";
				save();
				act(message.prompt);
			}
		}
	}, POLL_MS);

	function act(prompt) {
		const current = ++operation;
		const show = (line) => { if (current === operation) publish(line); };
		const finish = (status) => { if (current === operation) settle(status); };
		if (RESETS.has(prompt)) {
			show("reset");
			return finish();
		}
		if (prompt.split("\n")[0].startsWith("↻ fresh context")) {
			show("ready");
			return finish();
		}
		const [mode, ...rest] = prompt.split(" ");
		const argument = rest.join(" ");
		if (/count slowly/i.test(prompt)) {
			work = setTimeout(() => {
				show("counted");
				finish();
			}, 10000);
			return;
		}
		if (/pong/.test(prompt) && mode !== "reply") {
			show("pong");
			return finish();
		}
		switch (mode) {
			case "reply":
				show(argument);
				return finish();
			case "work":
				work = setTimeout(() => {
					show("worked");
					finish();
				}, Number(argument));
				return;
			case "block":
				return finish("blocked");
			case "dialog":
				dialogOnEsc = true;
				work = setTimeout(() => {
					show("worked");
					finish();
				}, Number(argument));
				return;
			case "exit":
				finish("done");
				return process.exit(0);
			case "spawn": {
				const spawned = child("__hang", []);
				show(`spawned ${spawned.pid}`);
				return finish();
			}
			case "owner":
				return request(argument, (response) => {
					show(response);
					finish();
				});
			case "owner-child": {
				executing = true;
				execute(
					process.execPath,
					[__filename, "__request", argument],
					(result) => { executing = false; show(result.stdout); finish(); },
				);
				return;
			}
			case "exec": {
				const [delay, ...argv] = rest;
				const [command, ...args] = JSON.parse(argv.join(" "));
				executing = true;
				setTimeout(() => {
					execute(command, args, (result) => {
						executing = false;
						show(JSON.stringify(result));
						finish();
					});
				}, Number(delay));
				return;
			}
			case "linger": {
				child("__linger", [pane, argument], { detached: true });
				const wait = setInterval(() => {
					const linger = readJson(join(pane, "linger.json"), null);
					if (!linger) return;
					clearInterval(wait);
					show(`linger ${linger.pid} ${linger.response}`);
					finish();
				}, POLL_MS);
				return;
			}
			case "orphan": {
				child("__orphan-intermediate", [pane, argument], { detached: true });
				const wait = setInterval(() => {
					const orphan = readJson(join(pane, "orphan.json"), null);
					if (!orphan) return;
					clearInterval(wait);
					show(`orphan ${orphan.pid} ${orphan.response}`);
					finish();
				}, POLL_MS);
				return;
			}
			default:
				show(`unknown fake mode: ${mode}`);
				return finish();
		}
	}
}

const RESETS = new Set(["/clear", "/new"]);

function stalls(prompt) {
	return (
		RESETS.has(prompt) &&
		readJson(join(dir, "reset-mode.json"), {}).mode === "stall"
	);
}

const [role, ...args] = process.argv.slice(2);
roles[role](args);
