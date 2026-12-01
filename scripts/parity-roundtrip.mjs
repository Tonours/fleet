import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { after, afterEach, describe, it } from "node:test";
import { call, cleanup, fixture, ready } from "./lib.ts";

const GIT = "/usr/bin/git";
const MINUTE = 60_000;
const ZONE = "Europe/Paris";
const builds = { ts: process.env.FLEET_REPO_TS, rust: process.env.FLEET_REPO };
const children = [];
let fakeDir;

afterEach(() => {
	for (const child of children.splice(0)) if (child.exitCode === null && child.signalCode === null) child.kill("SIGKILL");
	for (const { pid } of fakeDir ? lines(join(fakeDir, "pids.jsonl")) : []) {
		try {
			process.kill(pid, "SIGKILL");
		} catch {}
	}
	fakeDir = undefined;
	cleanup();
});
after(cleanup);

const lines = (path) =>
	existsSync(path)
		? readFileSync(path, "utf8")
				.split("\n")
				.filter(Boolean)
				.map((line) => JSON.parse(line))
		: [];

async function until(what, timeoutMs, probe) {
	const deadline = Date.now() + timeoutMs;
	while (Date.now() < deadline) {
		const value = probe();
		if (value !== undefined && value !== false) return value;
		await new Promise((resolve) => setTimeout(resolve, 100));
	}
	throw new Error(`timed out after ${timeoutMs} ms waiting for ${what}`);
}

function localMinute(ms) {
	const parts = new Intl.DateTimeFormat("en-US", { timeZone: ZONE, hour: "numeric", minute: "numeric", hourCycle: "h23" }).formatToParts(ms);
	const part = (type) => Number(parts.find((entry) => entry.type === type)?.value);
	return { hour: part("hour"), minute: part("minute") };
}

const git = (cwd, ...args) => execFileSync(GIT, ["-C", cwd, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8" });

function scene(target) {
	const fx = fixture(
		(bin) =>
			`timezone = "${ZONE}"\n[binaries]\nnode = "${process.execPath}"\nherdr = "${join(bin, "herdr")}"\ngit = "${GIT}"\nclaude = "${join(bin, "claude")}"\n`,
	);
	const state = join(fx.root, "herdr-state");
	const source = join(fx.root, "source");
	mkdirSync(state);
	mkdirSync(source);
	fakeDir = state;
	const herdr = join(fx.root, "bin", "herdr");
	writeFileSync(herdr, `#!/bin/sh\nFAKE_HERDR_DIR='${state}' exec '${process.execPath}' '${join(builds.ts, "test", "fake-herdr.cjs")}' "$@"\n`);
	chmodSync(herdr, 0o755);
	const proposals = [1, 2].map((n) => {
		const args = join(fx.root, `args-${n}.json`);
		writeFileSync(args, JSON.stringify({ body: `post ${n}` }));
		return `  fleet propose fake.post --args-file '${args}' --summary 'Post ${n}' > '${join(fx.root, `proposed-${n}.json`)}'`;
	});
	const harness = join(fx.root, "bin", "claude");
	writeFileSync(
		harness,
		[
			"#!/bin/sh",
			"prompt=$(cat)",
			'case "$prompt" in',
			'*"running tick "*)',
			...proposals,
			"  ;;",
			"esac",
			`printf '%s\\n' '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'`,
			"",
		].join("\n"),
	);
	chmodSync(harness, 0o755);
	const origin = join(fx.root, "origin.git");
	const seed = join(fx.root, "seed");
	const clone = join(fx.root, "clone");
	execFileSync(GIT, ["init", "--quiet", "--bare", "-b", "main", origin]);
	execFileSync(GIT, ["clone", "--quiet", origin, seed], { stdio: "ignore" });
	writeFileSync(join(seed, "README"), "seed\n");
	git(seed, "add", "README");
	git(seed, "commit", "--quiet", "-m", "seed");
	git(seed, "push", "--quiet", "origin", "HEAD:main");
	execFileSync(GIT, ["clone", "--quiet", origin, clone], { stdio: "ignore" });
	const projectDir = join(fx.root, "project");
	mkdirSync(projectDir);
	mkdirSync(join(fx.configDir, "projects"));
	writeFileSync(
		join(fx.configDir, "projects", "p1.md"),
		`---\ngoal: Ship the login\ndir: ${projectDir}\nrepos: [${clone}]\nthreadHarness:\n  kind: claude\n---\nRun the tests before you push.\n`,
	);
	mkdirSync(join(fx.configDir, "agents"));
	const { hour, minute } = localMinute(target);
	writeFileSync(
		join(fx.configDir, "agents", "poster.md"),
		`---\nharness:\n  kind: claude\ntools: [fake.post]\nautonomy:\n  fake.post: propose\ntriggers:\n  - id: once\n    kind: schedule\n    cron: "${minute} ${hour} * * *"\n---\nposter\n`,
	);
	const proposed = (n) => {
		const path = join(fx.root, `proposed-${n}.json`);
		return existsSync(path) && readFileSync(path, "utf8") ? JSON.parse(readFileSync(path, "utf8")) : undefined;
	};
	return { fx, state, source, proposed, calls: () => lines(join(source, "calls.jsonl")) };
}

async function daemon(build, fx, source) {
	const repo = builds[build];
	const child = spawn(process.execPath, [join(repo, "test", "effect-daemon.ts")], {
		cwd: repo,
		env: { ...process.env, FLEET_CONFIG_DIR: fx.configDir, FLEET_DATA_DIR: fx.dataDir, FAKE_EFFECT_DIR: source },
		stdio: ["ignore", "ignore", "pipe"],
	});
	children.push(child);
	let stderr = "";
	child.stderr.setEncoding("utf8").on("data", (chunk) => {
		stderr += chunk;
	});
	const exited = new Promise((resolve) => child.on("exit", (code, signal) => resolve({ code, signal })));
	const running = { child, stderr: () => stderr, exited };
	await ready(running);
	return running;
}

async function stop(running) {
	running.child.kill("SIGTERM");
	assert.deepEqual(await running.exited, { code: 0, signal: null }, running.stderr());
}

function cli(build, fx, ...args) {
	const env = { ...process.env, FLEET_SOCKET: fx.socket };
	delete env.FLEET_SESSION_ID;
	delete env.FLEET_DATA_DIR;
	return JSON.parse(execFileSync(process.execPath, [join(builds[build], "src", "cli", "main.ts"), ...args], { env, encoding: "utf8" }));
}

const context = async (fx) => {
	const answer = await call(fx.socket, { method: "context" });
	assert.equal(answer.ok, true, answer.error);
	return answer.result;
};

describe("round trip", () => {
	it("a TypeScript database runs under Rust and back under TypeScript: same context, every effect applied once", { timeout: 300_000 }, async () => {
		assert.ok(builds.ts && existsSync(join(builds.ts, "test", "effect-daemon.ts")), "FLEET_REPO_TS must point at the TypeScript checkout");
		const now = Date.now();
		const target = Math.floor(now / MINUTE) * MINUTE + (now % MINUTE > 40_000 ? 2 : 1) * MINUTE;
		const { fx, state, source, proposed, calls } = scene(target);
		const task = join(fx.root, "task.md");
		writeFileSync(task, "Fix the login redirect (TASK-E2E).\n");

		const a = await daemon("ts", fx, source);
		const thread = cli("ts", fx, "thread", "start", "p1", "--slug", "login", "--task-file", task).thread;
		const begin = lines(join(state, "calls.jsonl")).find(({ argv }) => argv[0] === "agent" && argv[1] === "start" && argv[2] === thread)?.argv;
		const pane = begin?.[begin.indexOf("--pane") + 1];
		assert.ok(pane, "the thread's pane");
		const argv = ["fleet", "question", "--text", "Merge the login fix now?", "--option", "a=Yes", "--option", "b=No"];
		const herdr = join(fx.root, "bin", "herdr");
		execFileSync(herdr, ["agent", "prompt", pane, `exec 0 ${JSON.stringify(argv)}`, "--wait", "--timeout", "60000"]);
		const output = JSON.parse(JSON.parse(execFileSync(herdr, ["agent", "read", pane, "--source", "recent", "--lines", "1"], { encoding: "utf8" })).stdout);
		const question = output.id;
		assert.deepEqual(output.from, { thread });
		await until("the poster tick", target - Date.now() + 30_000, () => / tick tick:poster:once:\S+ ok/.test(a.stderr()));
		const [first, second] = await until("both proposals", 10_000, () => proposed(1) && proposed(2) && [proposed(1), proposed(2)]);
		assert.equal((await call(fx.socket, { method: "approve", params: { id: first.id } })).ok, true);
		await until("the first effect", 20_000, () => a.stderr().includes(`effect ${first.id} applied`) && calls().length === 1);
		const before = await context(fx);
		assert.deepEqual(before.threads.map((entry) => entry.id), [thread]);
		assert.deepEqual(before.questions.map((entry) => entry.id), [question]);
		assert.deepEqual(before.proposals.map((entry) => entry.id), [second.id]);
		await stop(a);

		const b = await daemon("rust", fx, source);
		assert.deepEqual(await context(fx), before);
		assert.equal((await call(fx.socket, { method: "approve", params: { id: second.id } })).ok, true);
		await until("the second effect", 20_000, () => b.stderr().includes(`effect ${second.id} applied`) && calls().length === 2);
		const middle = await context(fx);
		await stop(b);
		assert.equal(b.stderr().includes(`effect ${first.id} `), false, b.stderr());

		const c = await daemon("ts", fx, source);
		assert.deepEqual(await context(fx), middle);
		await new Promise((resolve) => setTimeout(resolve, 3000));
		await stop(c);
		assert.equal(/effect \S+ (applied|intent committed)/.test(c.stderr()), false, c.stderr());
		assert.deepEqual(
			calls().map((entry) => entry.args),
			[{ body: "post 1" }, { body: "post 2" }],
		);
	});
});
