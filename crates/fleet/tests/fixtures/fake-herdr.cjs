const { spawn, execFile } = require("node:child_process");
const {
	appendFileSync,
	existsSync,
	mkdirSync,
	readFileSync,
	renameSync,
	rmdirSync,
	writeFileSync,
} = require("node:fs");
const { connect } = require("node:net");
const { join } = require("node:path");

const dir = process.env.FAKE_HERDR_DIR;
const statePath = join(dir, "state.json");
const WATCHDOG_MS = 500;
const POLL_MS = 20;
const GROUP_LEADER = ["/usr/bin/perl", "-e", "setpgrp(0, 0) or die $!; exec @ARGV"];

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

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

const readState = () => readJson(statePath, { next: 1, workspaces: {} });

// Like the herdr server, one change to the workspaces at a time: a command
// that writes the state holds this lock until its process exits.
function lockState() {
	const lock = join(dir, "state.lock");
	const deadline = Date.now() + 10_000;
	const pause = new Int32Array(new SharedArrayBuffer(4));
	for (;;) {
		try {
			mkdirSync(lock);
			break;
		} catch (error) {
			if (error.code !== "EEXIST" || Date.now() > deadline) throw error;
			Atomics.wait(pause, 0, 0, 5);
		}
	}
	process.on("exit", () => {
		try {
			rmdirSync(lock);
		} catch {}
	});
}
const paneDir = (paneId) => join(dir, paneId.replace(/:/g, "_"));
const recordPid = (role, pid) =>
	appendFileSync(join(dir, "pids.jsonl"), `${JSON.stringify({ role, pid })}\n`);

function isAlive(pid) {
	try {
		process.kill(pid, 0);
		return true;
	} catch (error) {
		return error.code === "EPERM";
	}
}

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

function child(role, args, options = {}, prefix = []) {
	const argv = [...prefix, process.execPath, __filename, role, ...args];
	const spawned = spawn(argv[0], argv.slice(1), {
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
	__shell([pane]) {
		watchdog();
		let started = false;
		setInterval(() => {
			const start = readJson(join(pane, "start.json"), null);
			if (started || !start) return;
			started = true;
			const spawned = child(
				"__agent",
				[pane, JSON.stringify(start)],
				{},
				GROUP_LEADER,
			);
			writeJson(join(pane, "agent-pid.json"), { pid: spawned.pid });
		}, POLL_MS);
	},
	__agent([pane, start]) {
		// GROUP_LEADER established our own group before exec. Include command
		// descendants, which have no watchdog of their own.
		watchdog(() => process.kill(-process.pid, "SIGKILL"));
		agent(pane, JSON.parse(start));
	},
	__request([method]) {
		request(method, (response) => process.stdout.write(response));
	},
	"__orphan-intermediate"([pane, method]) {
		watchdog();
		setTimeout(() => {
			child("__orphan-grandchild", [pane, method, String(process.pid)]);
			process.exit(0);
		}, 300);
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
		request("status", () =>
			writeJson(join(pane, "linger.json"), { pid: process.pid }),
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
			offset++;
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
					show(`linger ${linger.pid}`);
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

const COMMANDS = {
	"workspace create": {
		positional: 0,
		flags: {
			"--cwd": "value",
			"--label": "value",
			"--env": "multi",
			"--focus": "bool",
			"--no-focus": "bool",
		},
		run: workspaceCreate,
		writes: true,
	},
	"workspace close": { positional: 1, flags: {}, run: workspaceClose, writes: true },
	"workspace list": { positional: 0, flags: {}, run: workspaceList },
	"pane list": {
		positional: 0,
		flags: { "--workspace": "value" },
		run: paneList,
	},
	"pane close": { positional: 1, flags: {}, run: paneClose, writes: true },
	"tab create": {
		positional: 0,
		flags: {
			"--workspace": "value",
			"--cwd": "value",
			"--label": "value",
			"--env": "multi",
			"--focus": "bool",
			"--no-focus": "bool",
		},
		run: tabCreate,
		writes: true,
	},
	"tab close": { positional: 1, flags: {}, run: tabClose, writes: true },
	"tab rename": { positional: 2, flags: {}, run: tabRename },
	"agent start": {
		positional: 1,
		flags: { "--kind": "value", "--pane": "value", "--timeout": "value" },
		rest: true,
		run: agentStart,
	},
	"agent get": { positional: 1, flags: {}, run: agentGet },
	"agent prompt": {
		positional: 2,
		flags: { "--wait": "bool", "--until": "multi", "--timeout": "value" },
		run: agentPrompt,
	},
	"agent read": {
		positional: 1,
		flags: {
			"--source": "value",
			"--lines": "value",
			"--format": "value",
		},
		run: agentRead,
	},
	"agent send-keys": { positional: -1, flags: {}, run: agentSendKeys },
	"pane process-info": {
		positional: 0,
		flags: { "--pane": "value", "--current": "bool" },
		run: paneProcessInfo,
	},
	"notification show": { raw: true, run: notificationShow },
	"agent focus": { raw: true, run: agentFocus },
	"pane run": { positional: 2, flags: {}, run: paneRun },
	"pane report-metadata": { raw: true, run: paneReportMetadata },
	"plugin pane": { raw: true, run: pluginPane },
};

const RESETS = new Set(["/clear", "/new"]);

function stalls(prompt) {
	return (
		RESETS.has(prompt) &&
		readJson(join(dir, "reset-mode.json"), {}).mode === "stall"
	);
}

const SOURCES = new Set(["visible", "recent", "recent-unwrapped", "detection"]);

function usage(message) {
	process.stderr.write(`error: ${message}\n`);
	process.exit(2);
}

function fail(code, message) {
	process.stderr.write(
		`${JSON.stringify({ error: { code, message }, id: "cli:fake" })}\n`,
	);
	process.exit(1);
}

function succeed(result) {
	process.stdout.write(`${JSON.stringify({ id: "cli:fake", result })}\n`);
	process.exit(0);
}

function parse(spec, args) {
	const positional = [];
	const flags = {};
	let rest = [];
	for (let index = 0; index < args.length; index++) {
		const arg = args[index];
		if (arg === "--" && spec.rest) {
			rest = args.slice(index + 1);
			break;
		}
		if (arg.startsWith("--")) {
			const kind = spec.flags[arg];
			if (!kind) usage(`unexpected argument '${arg}' found`);
			if (kind === "bool") {
				flags[arg] = true;
				continue;
			}
			const value = args[++index];
			if (value === undefined) usage(`a value is required for '${arg}'`);
			if (kind === "multi") flags[arg] = [...(flags[arg] ?? []), value];
			else flags[arg] = value;
			continue;
		}
		positional.push(arg);
	}
	if (spec.positional >= 0 && positional.length !== spec.positional) {
		usage(`expected ${spec.positional} positional arguments`);
	}
	return { positional, flags, rest };
}

function findPane(target) {
	const state = readState();
	const open = Object.values(state.workspaces).filter(
		(workspace) => !workspace.rootClosed,
	);
	for (const workspace of open) {
		if (workspace.paneId === target) return workspace;
	}
	for (const workspace of open) {
		const self = readJson(join(paneDir(workspace.paneId), "agent.json"), null);
		if (self?.name === target) return workspace;
	}
	return null;
}

function liveAgent(target) {
	const workspace = findPane(target);
	if (!workspace) return null;
	const self = readJson(join(paneDir(workspace.paneId), "agent.json"), null);
	if (!self || !isAlive(self.pid)) return null;
	return { workspace, self };
}

const agentInfo = ({ workspace, self }) => ({
	name: self.name,
	agent: self.kind,
	agent_status: self.status,
	pane_id: workspace.paneId,
	workspace_id: workspace.workspaceId,
	tab_id: workspace.tabId,
	terminal_id: `term-${workspace.paneId}`,
	cwd: workspace.cwd,
	focused: false,
	revision: self.seq,
});

function spawnShell(workspace, flags) {
	const env = { ...process.env };
	for (const pair of flags["--env"] ?? []) {
		const at = pair.indexOf("=");
		if (at < 1) usage(`invalid --env '${pair}'`);
		env[pair.slice(0, at)] = pair.slice(at + 1);
	}
	const pane = paneDir(workspace.paneId);
	mkdirSync(pane, { recursive: true });
	const shell = child("__shell", [pane], {
		cwd: workspace.cwd,
		env,
		detached: true,
	});
	workspace.shellPid = shell.pid;
}

const tabEntries = (state, workspaceId) =>
	Object.entries(state.workspaces).filter(
		([, entry]) => entry.tabOf === workspaceId,
	);

function tabCreate({ flags }) {
	const state = readState();
	const workspaceId = flags["--workspace"] ?? "";
	if (!state.workspaces[workspaceId] || state.workspaces[workspaceId].tabOf)
		fail("workspace_not_found", `workspace ${workspaceId} not found`);
	const number = state.next++;
	const tab = {
		workspaceId,
		tabOf: workspaceId,
		tabId: `${workspaceId}:t${number}`,
		paneId: `${workspaceId}:p${number}`,
		cwd: flags["--cwd"] ?? process.cwd(),
		label: flags["--label"] ?? `tab ${number}`,
	};
	spawnShell(tab, flags);
	state.workspaces[`${workspaceId}#${number}`] = tab;
	writeJson(statePath, state);
	succeed({
		type: "tab_created",
		tab: { tab_id: tab.tabId, workspace_id: workspaceId, label: tab.label },
		root_pane: {
			pane_id: tab.paneId,
			workspace_id: workspaceId,
			tab_id: tab.tabId,
		},
	});
}

function workspaceCreate({ flags }) {
	const state = readState();
	const number = state.next++;
	const workspaceId = `w${number}`;
	const workspace = {
		workspaceId,
		tabId: `${workspaceId}:t1`,
		paneId: `${workspaceId}:p1`,
		cwd: flags["--cwd"] ?? process.cwd(),
		label: flags["--label"] ?? `workspace ${number}`,
	};
	spawnShell(workspace, flags);
	state.workspaces[workspaceId] = workspace;
	writeJson(statePath, state);
	succeed({
		type: "workspace_created",
		workspace: {
			workspace_id: workspaceId,
			label: workspace.label,
			number,
			focused: false,
		},
		tab: { tab_id: workspace.tabId, workspace_id: workspaceId },
		root_pane: {
			pane_id: workspace.paneId,
			workspace_id: workspaceId,
			tab_id: workspace.tabId,
		},
	});
}

function workspaceList() {
	const state = readState();
	succeed({
		type: "workspace_list",
		workspaces: Object.values(state.workspaces)
			.filter((workspace) => !workspace.tabOf)
			.map((workspace) => ({
			workspace_id: workspace.workspaceId,
			label: workspace.label,
		})),
	});
}

async function workspaceClose({ positional: [workspaceId] }) {
	const state = readState();
	const workspace = state.workspaces[workspaceId];
	if (!workspace || workspace.tabOf)
		fail("workspace_not_found", `workspace ${workspaceId} not found`);
	if (existsSync(join(dir, "close-error"))) {
		fail("server_not_running", "herdr server is not running");
	}
	killRoot(workspace);
	delete state.workspaces[workspaceId];
	for (const [key, tab] of tabEntries(state, workspaceId)) {
		killRoot(tab);
		delete state.workspaces[key];
	}
	writeJson(statePath, state);
	await sleep(readJson(join(dir, "close-delay.json"), {}).ms ?? 0);
	succeed({ type: "ok" });
}

function killRoot(workspace) {
	const pane = paneDir(workspace.paneId);
	const self = readJson(join(pane, "agent.json"), null);
	const spawned = readJson(join(pane, "agent-pid.json"), null);
	for (const target of [
		-workspace.shellPid,
		workspace.shellPid,
		-self?.pid,
		-spawned?.pid,
		spawned?.pid,
	]) {
		try {
			if (target) process.kill(target, "SIGKILL");
		} catch {}
	}
}

// Like herdr, closing the last pane closes its workspace.
function paneClose({ positional: [paneId] }) {
	const state = readState();
	for (const [key, workspace] of Object.entries(state.workspaces)) {
		const tabs = workspace.tabs ?? [];
		if (workspace.tabOf && workspace.paneId === paneId) {
			closeTabEntry(state, key);
		} else if (!workspace.rootClosed && workspace.paneId === paneId) {
			killRoot(workspace);
			workspace.rootClosed = true;
			dropEmpty(state, key);
		} else if (tabs.some((tab) => tab.paneId === paneId)) {
			workspace.tabs = tabs.filter((tab) => tab.paneId !== paneId);
			dropEmpty(state, key);
		} else continue;
		writeJson(statePath, state);
		return succeed({ type: "ok" });
	}
	fail("pane_not_found", `pane ${paneId} not found`);
}

function paneRun({ positional: [paneId] }) {
	if (!findPane(paneId)) fail("pane_not_found", `pane ${paneId} not found`);
	return succeed({ type: "ok" });
}

function dropEmpty(state, workspaceId) {
	const workspace = state.workspaces[workspaceId];
	if (
		workspace?.rootClosed &&
		!workspace.tabs?.length &&
		!tabEntries(state, workspaceId).length
	)
		delete state.workspaces[workspaceId];
}

function closeTabEntry(state, key) {
	const tab = state.workspaces[key];
	killRoot(tab);
	delete state.workspaces[key];
	dropEmpty(state, tab.tabOf);
}

async function agentStart({ positional: [name], flags, rest }) {
	const workspace = findPane(flags["--pane"] ?? "");
	if (!workspace || workspace.paneId !== flags["--pane"]) {
		fail("pane_not_found", "pane not found");
	}
	const timeout = Number(flags["--timeout"] ?? 30000);
	if (!Number.isInteger(timeout) || timeout < 1 || timeout > 300000) {
		usage("invalid --timeout");
	}
	const busy = readJson(join(dir, "start-busy.json"), { remaining: 0 });
	if (busy.remaining > 0) {
		writeJson(join(dir, "start-busy.json"), { remaining: busy.remaining - 1 });
		fail(
			"agent_pane_busy",
			`agent target pane ${workspace.paneId} is not an available shell`,
		);
	}
	const pane = paneDir(workspace.paneId);
	const shows = readJson(join(dir, "start-mode.json"), {}).screen;
	if (shows) appendFileSync(join(pane, "screen.txt"), shows);
	writeJson(join(pane, "start.json"), {
		name,
		kind: flags["--kind"],
		args: rest,
	});
	const deadline = Date.now() + timeout;
	while (Date.now() < deadline) {
		const self = readJson(join(pane, "agent.json"), null);
		if (self) {
			const replyDeadline = Date.now() + 10_000;
			while (
				readJson(join(dir, "start-reply-delay.json"), {}).hold &&
				Date.now() < replyDeadline
			) {
				await sleep(POLL_MS);
			}
			await sleep(readJson(join(dir, "start-reply-delay.json"), {}).ms ?? 0);
			if (self.status === "blocked") {
				fail("agent_not_ready", `agent ${name} is blocked`);
			}
			succeed({
				type: "agent_started",
				agent: agentInfo({ workspace, self }),
				argv: [flags["--kind"], ...rest],
			});
		}
		await sleep(POLL_MS);
	}
	fail("timeout", `agent ${name} did not start`);
}

function agentGet({ positional: [target] }) {
	const found = liveAgent(target);
	if (!found) fail("agent_not_found", `agent target ${target} not found`);
	succeed({ type: "agent_info", agent: agentInfo(found) });
}

async function agentPrompt({ positional: [target, text], flags }) {
	const found = liveAgent(target);
	if (!found) fail("agent_not_found", `agent target ${target} not found`);
	if (found.self.status === "blocked") {
		fail("agent_blocked", `agent ${target} is blocked`);
	}
	const pane = paneDir(found.workspace.paneId);
	appendFileSync(
		join(pane, "inbox.jsonl"),
		`${JSON.stringify({ prompt: text })}\n`,
	);
	if (!flags["--wait"])
		succeed({ type: "agent_prompted", agent: agentInfo(found) });
	if (stalls(text)) {
		fail("agent_prompt_stalled", `agent ${target} never showed working`);
	}
	const deadline = Date.now() + Number(flags["--timeout"] ?? 600000);
	while (Date.now() < deadline) {
		const self = readJson(join(pane, "agent.json"), found.self);
		if (self.seq > found.self.seq) {
			const info = agentInfo({ workspace: found.workspace, self });
			if (readJson(join(dir, "prompt-shape.json"), {}).shape === "matched") {
				succeed({
					type: "wait_matched",
					event: {
						event: "pane_agent_status_changed",
						data: { pane_id: info.pane_id, agent_status: info.agent_status },
					},
				});
			}
			succeed({ type: "agent_prompted", agent: info });
		}
		await sleep(POLL_MS);
	}
	fail("timeout", `agent ${target} did not settle`);
}

function agentRead({ positional: [target], flags }) {
	const workspace = findPane(target);
	if (!workspace) fail("agent_not_found", `agent target ${target} not found`);
	const source = flags["--source"] ?? "visible";
	if (!SOURCES.has(source)) usage(`invalid value '${source}' for '--source'`);
	const lines = Number(flags["--lines"] ?? 50);
	let screen = "";
	try {
		screen = readFileSync(
			join(paneDir(workspace.paneId), "screen.txt"),
			"utf8",
		);
	} catch {}
	const rows = screen.split("\n").filter(Boolean);
	const self = readJson(join(paneDir(workspace.paneId), "agent.json"), null);
	const marker = { claude: "❯", codex: "»" }[self?.kind];
	if (source === "visible" && marker) {
		const draft = readJson(join(paneDir(workspace.paneId), "draft.json"), {});
		const edge = self.kind === "claude" ? "─".repeat(20) : "";
		rows.push(edge, `${marker} ${draft.text ?? ""}`.trimEnd(), edge);
	}
	process.stdout.write(rows.slice(-lines).join("\n"));
	process.exit(0);
}

async function agentSendKeys({ positional: [target, ...keys] }) {
	if (!target || keys.length === 0) usage("expected a target and keys");
	const found = liveAgent(target);
	if (!found) fail("agent_not_found", `agent target ${target} not found`);
	const pane = paneDir(found.workspace.paneId);
	for (const key of keys) {
		appendFileSync(join(pane, "inbox.jsonl"), `${JSON.stringify({ key })}\n`);
	}
	const deadline = Date.now() + WATCHDOG_MS;
	while (found.self.status === "working" && Date.now() < deadline) {
		if (readJson(join(pane, "agent.json"), found.self).seq > found.self.seq) {
			break;
		}
		await sleep(POLL_MS);
	}
	succeed({ type: "ok" });
}

function extraPane(paneId) {
	for (const workspace of Object.values(readState().workspaces)) {
		const tab = (workspace.tabs ?? []).find((entry) => entry.paneId === paneId);
		if (tab) return tab;
	}
	return null;
}

function paneList({ flags }) {
	const state = readState();
	const workspace = state.workspaces[flags["--workspace"] ?? ""];
	if (!workspace || workspace.tabOf)
		fail("workspace_not_found", "workspace not found");
	const self = readJson(join(paneDir(workspace.paneId), "agent.json"), null);
	const pane = (paneId, tabId, agent) => ({
		pane_id: paneId,
		tab_id: tabId,
		workspace_id: workspace.workspaceId,
		...(agent ? { agent } : {}),
	});
	succeed({
		type: "pane_list",
		panes: [
			...(workspace.rootClosed
				? []
				: [pane(workspace.paneId, workspace.tabId, self?.kind)]),
			...(workspace.tabs ?? []).map((tab) =>
				pane(tab.paneId, tab.tabId, tab.agent),
			),
			...tabEntries(state, workspace.workspaceId).map(([, tab]) =>
				pane(
					tab.paneId,
					tab.tabId,
					readJson(join(paneDir(tab.paneId), "agent.json"), null)?.kind,
				),
			),
		],
	});
}

function tabClose({ positional: [tabId] }) {
	const state = readState();
	const created = Object.entries(state.workspaces).find(
		([, entry]) => entry.tabOf && entry.tabId === tabId,
	);
	if (created) {
		closeTabEntry(state, created[0]);
		writeJson(statePath, state);
		return succeed({ type: "ok" });
	}
	for (const workspace of Object.values(state.workspaces)) {
		const tabs = workspace.tabs ?? [];
		if (tabs.some((tab) => tab.tabId === tabId)) {
			workspace.tabs = tabs.filter((tab) => tab.tabId !== tabId);
			writeJson(statePath, state);
			return succeed({ type: "ok" });
		}
	}
	fail("tab_not_found", `tab ${tabId} not found`);
}

function tabRename({ positional: [tabId, label] }) {
	succeed({ type: "tab_info", tab: { tab_id: tabId, label } });
}

function paneProcessInfo({ flags }) {
	const forced = readJson(join(dir, "process-info-error.json"), null);
	if (forced && (forced.pane ?? flags["--pane"]) === flags["--pane"]) {
		fail(forced.code, forced.message ?? forced.code);
	}
	const extra = extraPane(flags["--pane"] ?? "");
	if (extra) {
		return succeed({
			type: "pane_process_info",
			process_info: {
				pane_id: extra.paneId,
				shell_pid: extra.shellPid ?? 9999901,
				foreground_process_group_id: extra.idle ? (extra.shellPid ?? 9999901) : 200,
				foreground_processes: [
					{
						pid: extra.shellPid ?? 9999901,
						name: extra.process ?? "zsh",
					},
				],
			},
		});
	}
	const workspace = findPane(flags["--pane"] ?? "");
	if (!workspace || workspace.paneId !== flags["--pane"]) {
		fail("pane_not_found", "pane not found");
	}
	const self = readJson(join(paneDir(workspace.paneId), "agent.json"), null);
	const report = readJson(join(dir, "pane-report.json"), {});
	const shellPid =
		"shellPid" in report
			? report.shellPid
			: (workspace.reportedShellPid ?? workspace.shellPid);
	const foreground =
		report.foreground === "shell"
			? shellPid
			: report.foreground === null
				? null
			: (report.foreground ??
				(self && isAlive(self.pid) ? self.pid : shellPid));
	succeed({
		type: "pane_process_info",
		process_info: {
			pane_id: workspace.paneId,
			shell_pid: shellPid,
			foreground_process_group_id: foreground,
			foreground_processes:
				foreground === null ? [] : [{ pid: foreground, name: "node" }],
		},
	});
}

const SOUNDS = new Set(["none", "done", "request"]);

function options(args, names) {
	const flags = {};
	for (let index = 0; index < args.length; index += 2) {
		const [name, value] = [args[index], args[index + 1]];
		if (!names.has(name)) unknownOption(name);
		if (value === undefined) usage(`a value is required for '${name}'`);
		if (value.startsWith("-")) unknownOption(value);
		flags[name] = [...(flags[name] ?? []), value];
	}
	return flags;
}

function unknownOption(arg) {
	process.stdout.write(`unknown option: ${arg}\n`);
	process.exit(2);
}

async function notificationShow({ args }) {
	const [title, ...rest] = args;
	if (title === undefined) usage("a title is required");
	const flags = Object.fromEntries(
		Object.entries(
			options(rest, new Set(["--body", "--sound", "--position"])),
		).map(([name, values]) => [name, values.at(-1)]),
	);
	if (flags["--sound"] !== undefined && !SOUNDS.has(flags["--sound"])) {
		usage(`invalid value '${flags["--sound"]}' for '--sound'`);
	}
	while (existsSync(join(dir, "hold-notification"))) {
		await new Promise((resolve) => setTimeout(resolve, 20));
	}
	if (existsSync(join(dir, "notification-fails"))) {
		fail("notification_failed", "cannot show the notification");
	}
	appendFileSync(
		join(dir, "notifications.jsonl"),
		`${JSON.stringify({ title, body: flags["--body"] ?? null, sound: flags["--sound"] ?? null })}\n`,
	);
	process.stdout.write("notification shown\n");
}

function agentFocus({ args: rest }) {
	if (rest.length !== 1 || rest[0].startsWith("-")) {
		usage("expected one target");
	}
	if (!findPane(rest[0])) {
		fail("agent_not_found", `agent target ${rest[0]} not found`);
	}
	if (existsSync(join(dir, "focus-fails"))) {
		fail("focus_failed", "cannot focus the agent");
	}
	appendFileSync(
		join(dir, "focus.jsonl"),
		`${JSON.stringify({ target: rest[0] })}\n`,
	);
	process.stdout.write("focused\n");
}

function pluginPane({ args }) {
	const [verb, ...rest] = args;
	if (verb !== "open") usage(`unrecognized subcommand 'plugin pane ${verb}'`);
	const flags = options(
		rest.filter((arg) => arg !== "--focus" && arg !== "--no-focus"),
		new Set(["--plugin", "--entrypoint", "--placement", "--workspace"]),
	);
	if (!flags["--plugin"] || !flags["--entrypoint"]) {
		usage("--plugin and --entrypoint are required");
	}
	if (existsSync(join(dir, "plugin-pane-fails"))) {
		fail("plugin_not_found", `plugin ${flags["--plugin"].at(-1)} not found`);
	}
	const workspace = flags["--workspace"]?.at(-1) ?? "w0";
	succeed({
		type: "plugin_pane_opened",
		plugin_pane: {
			plugin_id: flags["--plugin"].at(-1),
			entrypoint: flags["--entrypoint"].at(-1),
			pane: { pane_id: `${workspace}:board`, tab_id: `${workspace}:board-tab` },
		},
	});
}

function paneReportMetadata({ args }) {
	const [pane, ...rest] = args;
	if (pane === undefined || pane.startsWith("-"))
		usage("a pane id is required");
	const flags = options(
		rest,
		new Set([
			"--source",
			"--seq",
			"--ttl-ms",
			"--agent",
			"--display-agent",
			"--token",
		]),
	);
	const report = { tokens: {} };
	for (const token of flags["--token"] ?? []) {
		const at = token.indexOf("=");
		if (at < 1) usage(`invalid token '${token}'`);
		report.tokens[token.slice(0, at)] = token.slice(at + 1);
	}
	for (const [name, key] of [
		["--seq", "seq"],
		["--ttl-ms", "ttlMs"],
	]) {
		const value = flags[name]?.at(-1);
		if (value === undefined) continue;
		if (!/^\d+$/.test(value)) usage(`invalid value for '${name}'`);
		report[key] = Number(value);
	}
	for (const [name, key] of [
		["--agent", "agent"],
		["--display-agent", "displayAgent"],
	]) {
		const value = flags[name]?.at(-1);
		if (value !== undefined) report[key] = value;
	}
	report.source = flags["--source"]?.at(-1);
	if (report.source === undefined) usage("missing required --source");
	if (!findPane(pane)) fail("pane_not_found", `pane ${pane} not found`);
	if (existsSync(join(dir, "metadata-fails"))) {
		fail("metadata_failed", "cannot report the metadata");
	}
	appendFileSync(
		join(dir, "metadata.jsonl"),
		`${JSON.stringify({ pane, ...report })}\n`,
	);
	process.stdout.write("reported\n");
}

function statusText() {
	const running = !existsSync(join(dir, "server-down"));
	return [
		"client:",
		"  version: 0.9.0",
		"  channel: stable",
		"  protocol: 22",
		"",
		"server:",
		running ? "  status: running" : "  status: not running",
		...(running ? ["  version: 0.9.0"] : []),
		"  socket: /tmp/fake-herdr.sock",
		"",
		"update:",
		"  restart_needed: no",
		"",
	].join("\n");
}

async function main() {
	let args = process.argv.slice(2);
	const role = roles[args[0]];
	if (role) return role(args.slice(1));
	appendFileSync(
		join(dir, "calls.jsonl"),
		`${JSON.stringify({ argv: args, at: new Date().toISOString() })}\n`,
	);
	if (args[0] === "--session") {
		if (!args[1]) usage("a value is required for '--session'");
		args = args.slice(2);
	}
	if (args[0] === "--version") {
		const version = readJson(join(dir, "version.json"), {}).version ?? "0.9.0";
		process.stdout.write(`herdr ${version}\n`);
		return;
	}
	if (args[0] === "status" && args.length === 1) {
		process.stdout.write(statusText());
		return;
	}
	const spec = COMMANDS[`${args[0]} ${args[1]}`];
	if (!spec) usage(`unrecognized subcommand '${args.slice(0, 2).join(" ")}'`);
	if (existsSync(join(dir, "server-down"))) {
		fail("server_not_running", "herdr server is not running");
	}
	const mode = readJson(join(dir, "output-mode.json"), {}).mode;
	if (mode === "garbage") {
		process.stdout.write("not json\n");
		return;
	}
	if (mode === "hang") return watchdog();
	if (mode === "exit2") usage("forced usage error");
	if (mode === "self-kill") process.kill(process.pid, "SIGKILL");
	if (spec.writes) lockState();
	await spec.run(
		spec.raw ? { args: args.slice(2) } : parse(spec, args.slice(2)),
	);
}

main();
