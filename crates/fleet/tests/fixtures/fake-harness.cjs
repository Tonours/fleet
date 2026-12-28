const { spawn, spawnSync } = require("node:child_process");
const { appendFileSync, readFileSync, writeFileSync } = require("node:fs");
const { connect } = require("node:net");
const { join } = require("node:path");

const argv = process.argv.slice(2);
const logPath =
	process.env.FAKE_HARNESS_LOG || join(process.cwd(), "fake-harness.log");

const log = (entry) => {
	appendFileSync(
		logPath,
		`${JSON.stringify({ pid: process.pid, ...entry })}\n`,
	);
};

const hang = () => setInterval(() => {}, 1000);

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

function grandchild(script, options = {}) {
	const child = spawn(process.execPath, [__filename, ...script], {
		stdio: "ignore",
		...options,
	});
	child.unref();
	return child.pid;
}

if (argv[0] === "__hang") {
	hang();
} else if (argv[0] === "__request") {
	request(argv[1], (response) => process.stdout.write(response));
} else if (argv[0] === "__orphan-intermediate") {
	setTimeout(() => {
		grandchild(["__orphan-grandchild", argv[1], String(process.pid)]);
		process.exit(0);
	}, 300);
} else if (argv[0] === "__orphan-grandchild") {
	const wait = setInterval(() => {
		if (process.ppid === Number(argv[2])) return;
		clearInterval(wait);
		request(argv[1], (response) => {
			log({ role: "orphan", response });
			hang();
		});
	}, 20);
} else if (argv[0] === "--version" || argv[0] === "notification") {
	// A daemon given this program as its herdr leaves the input open: refuse at once.
	process.exitCode = 1;
} else {
	harness();
}

function harness() {
	const kind =
		argv[0] === "exec" ? "codex" : argv.includes("--mode") ? "pi" : "claude";
	if (argv.includes("--fake-exit-early")) {
		log({ kind, early: true });
		process.exit(1);
	}
	process.stdout.on("error", () => {});
	let stdin = "";
	process.stdin.setEncoding("utf8");
	process.stdin.on("data", (chunk) => {
		stdin += chunk;
	});
	process.stdin.on("end", () => {
		log({
			kind,
			argv,
			stdin,
			cwd: process.cwd(),
			env: {
				FLEET_SESSION_ID: process.env.FLEET_SESSION_ID,
				FLEET_SOCKET: process.env.FLEET_SOCKET,
				PATH: process.env.PATH,
				CLAUDE_CONFIG_DIR: process.env.CLAUDE_CONFIG_DIR,
			},
		});
		act(kind, stdin.trim());
	});
}

function write(events, exitCode = 0) {
	process.stdout.write(
		events.map((event) => `${JSON.stringify(event)}\n`).join(""),
		() => {
			process.exit(exitCode);
		},
	);
}

function reply(kind, text) {
	if (kind === "claude") {
		write([
			{ type: "system", subtype: "init", session_id: "fake", model: "fake" },
			{
				type: "result",
				subtype: "success",
				is_error: false,
				result: text,
				usage: {
					input_tokens: 3,
					cache_creation_input_tokens: 5,
					cache_read_input_tokens: 7,
					output_tokens: 2,
				},
			},
		]);
	} else if (kind === "codex") {
		write([
			{ type: "thread.started", thread_id: "fake" },
			{ type: "turn.started" },
			{
				type: "item.completed",
				item: { id: "item_0", type: "agent_message", text },
			},
			{
				type: "turn.completed",
				usage: { input_tokens: 15, cached_input_tokens: 7, output_tokens: 2 },
			},
		]);
	} else {
		write([
			{
				type: "message_end",
				message: {
					role: "assistant",
					content: [{ type: "text", text }],
					usage: { input: 3, output: 2, cacheRead: 7, cacheWrite: 5 },
					stopReason: "stop",
				},
			},
			{ type: "agent_end", messages: [] },
		]);
	}
}

function fail(kind, message) {
	if (kind === "claude") {
		write(
			[{ type: "result", subtype: "success", is_error: true, result: message }],
			1,
		);
	} else if (kind === "codex") {
		write(
			[
				{ type: "thread.started", thread_id: "fake" },
				{ type: "error", message },
				{ type: "turn.failed", error: { message } },
			],
			1,
		);
	} else {
		process.stderr.write(`Error: ${message}\n`, () => process.exit(1));
	}
}

function act(kind, prompt) {
	const [mode = ""] = prompt.split(/\s/, 1);
	const argument = prompt.slice(mode.length + 1);
	switch (mode) {
		case "reply":
			return reply(kind, argument);
		case "fail":
			return fail(kind, argument);
		case "garbage":
			process.stdout.write("not json\n", () => process.exit(0));
			return;
		case "hang":
			log({ grandchild: grandchild(["__hang"]) });
			return hang();
		case "hang-setsid":
			log({ grandchild: grandchild(["__hang"], { detached: true }) });
			return hang();
		case "linger":
			log({ grandchild: grandchild(["__hang"]) });
			return reply(kind, argument);
		case "trap":
		case "trap-ready":
			process.on("SIGTERM", () => log({ trapped: true }));
			if (mode === "trap-ready") log({ ready: true });
			return hang();
		case "owner":
			return request(argument, (response) => reply(kind, response));
		case "owner-child": {
			const child = spawnSync(
				process.execPath,
				[__filename, "__request", argument],
				{
					encoding: "utf8",
					env: process.env,
				},
			);
			return reply(kind, child.stdout);
		}
		case "orphan":
			return orphan(kind, argument);
		case "run":
			return reply(
				kind,
				JSON.stringify(run(JSON.parse(argument.split("\n")[0]))),
			);
		case "calc":
			return calc(kind, prompt);
		case "reviews":
			return reviews(kind, prompt);
		case "brief": {
			const marker = "Changes, as JSON: ";
			const line = prompt.split("\n").find((text) => text.startsWith(marker));
			const changes = line ? JSON.parse(line.slice(marker.length)) : [];
			return reply(
				kind,
				`The fleet kept working while you were away.\n\n${changes.length} changes: ${changes[0] ?? "none"}.\nNothing needs you urgently.\nThis fourth line is dropped.`,
			);
		}
		case "flood":
			return flood();
		case "stderr": {
			const size = Number(argument);
			const body = `START${"e".repeat(size - 8)}END`;
			process.stderr.write(body, () => process.exit(1));
			return;
		}
		default:
			return reply(kind, `unknown fake mode: ${mode}`);
	}
}

function run(commands) {
	return commands.map(([command, ...args]) => {
		const child = spawnSync(command, args, {
			encoding: "utf8",
			env: process.env,
		});
		return {
			status: child.status,
			stdout: child.stdout,
			stderr: child.stderr,
			...(child.error ? { error: child.error.message } : {}),
		};
	});
}

function fold(request) {
	let value = null;
	for (const [, op, digits] of request.matchAll(/([-+*/×])?\s*(\d+)/g)) {
		const number = Number(digits);
		if (value === null || op === undefined) value = number;
		else if (op === "+") value += number;
		else if (op === "-") value -= number;
		else if (op === "/") value /= number;
		else value *= number;
	}
	return value;
}

function calc(kind, prompt) {
	const id = /answering ask (\S+) from /.exec(prompt)?.[1];
	const marker = "\nRequest:\n";
	const request = prompt.slice(prompt.indexOf(marker) + marker.length);
	const answer = String(fold(request));
	setTimeout(
		() => {
			const file = join(process.cwd(), `answer-${process.pid}.txt`);
			writeFileSync(file, answer);
			const child = spawnSync("fleet", ["answer", id, "--file", file], {
				encoding: "utf8",
				env: process.env,
			});
			log({
				calc: { id, request, answer, status: child.status },
				stdout: child.stdout,
				stderr: child.stderr,
			});
			reply(kind, child.stdout);
		},
		Number(process.env.FAKE_CALC_DELAY_MS ?? 0),
	);
}

function reviews(kind, prompt) {
	const id = /answering ask (\S+) from /.exec(prompt)?.[1];
	const context = spawnSync("fleet", ["context"], {
		encoding: "utf8",
		env: process.env,
	});
	const state = JSON.parse(context.stdout).reviews;
	const answer = state
		? state.prs.map((pr) => `${pr.repo}#${pr.number} ${pr.state}`).join("\n")
		: "no review state";
	const file = join(process.cwd(), `answer-${process.pid}.txt`);
	writeFileSync(file, answer);
	const child = spawnSync("fleet", ["answer", id, "--file", file], {
		encoding: "utf8",
		env: process.env,
	});
	reply(kind, child.stdout);
}

function orphan(kind, method) {
	const intermediate = grandchild(["__orphan-intermediate", method], {
		detached: true,
	});
	log({ intermediate });
	const wait = setInterval(() => {
		const entry = readFileSync(logPath, "utf8")
			.split("\n")
			.filter(Boolean)
			.map((line) => JSON.parse(line))
			.find((line) => line.role === "orphan");
		if (!entry) return;
		clearInterval(wait);
		log({ grandchild: entry.pid });
		reply(kind, entry.response);
	}, 20);
}

function flood() {
	const chunk = `${"x".repeat(1024 * 1024 - 1)}\n`;
	let written = 0;
	const pump = () => {
		while (written < 20) {
			written++;
			if (!process.stdout.write(chunk))
				return process.stdout.once("drain", pump);
		}
		hang();
	};
	pump();
}
