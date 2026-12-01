#!/usr/bin/env node
import { execFileSync, spawnSync } from "node:child_process";
import {
	chmodSync,
	copyFileSync,
	cpSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	rmSync,
	symlinkSync,
	writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const BASELINE = "349e9d6";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const option = (name, fallback) => {
	const at = args.indexOf(name);
	return at === -1 ? fallback : args[at + 1];
};
const fail = (message) => {
	process.stderr.write(`parity-e2e: ${message}\n`);
	process.exit(2);
};
const target = option("--target", "rust");
const verifier = resolve(option("--verify", join(root, "..", "fleet-verify")));
const only = option("--only", "").split(",").filter(Boolean);
const keep = args.includes("--keep");
if (!["rust", "ts"].includes(target)) fail(`unknown --target ${target}`);
if (!existsSync(join(verifier, "e2e", "lib.ts"))) fail(`no fleet-verify at ${verifier}, pass --verify <dir>`);

const sh = (file, argv, options = {}) =>
	execFileSync(file, argv, { stdio: ["ignore", "pipe", "inherit"], encoding: "utf8", ...options });
const say = (line) => process.stdout.write(`parity-e2e: ${line}\n`);
const work = mkdtempSync("/tmp/fleet-parity-");

function baseline() {
	const dir = join(work, "ts");
	sh("git", ["-C", root, "worktree", "add", "--detach", "-q", dir, BASELINE]);
	sh("corepack", ["pnpm", "install", "--frozen-lockfile", "--prefer-offline", "--silent"], {
		cwd: dir,
		env: { ...process.env, COREPACK_ENABLE_DOWNLOAD_PROMPT: "0" },
	});
	return dir;
}

const ENTRIES = {
	"src/daemon/main.ts": "fleet-daemon",
	"src/cli/main.ts": "fleet",
	"src/service/main.ts": "fleet-service",
	"scripts/context-size.ts": "fleet-context-size",
	"scripts/smoke-herdr.ts": "fleet-smoke-herdr",
	"test/effect-daemon.ts": "effect-daemon",
};

function shim(ts) {
	sh("cargo", ["build", "--release", "--locked", "--bins", "--examples"], { cwd: root, stdio: "inherit" });
	const release = join(resolve(root, process.env.CARGO_TARGET_DIR || "target"), "release");
	const dir = join(work, "rust");
	mkdirSync(join(dir, "bin"), { recursive: true });
	for (const [entry, binary] of Object.entries(ENTRIES)) {
		const built = binary === "effect-daemon" ? join(release, "examples", binary) : join(release, binary);
		if (!existsSync(built)) fail(`missing ${built}`);
		const installed = join(dir, "bin", binary);
		copyFileSync(built, installed);
		chmodSync(installed, 0o755);
		mkdirSync(join(dir, dirname(entry)), { recursive: true });
		writeFileSync(
			join(dir, entry),
			`process.execve(${JSON.stringify(installed)}, [${JSON.stringify(installed)}, ...process.argv.slice(2)], process.env);\n`,
		);
	}
	const fixtures = join(root, "crates", "fleet", "tests", "fixtures");
	for (const name of readdirSync(fixtures).filter((name) => name.endsWith(".cjs"))) {
		copyFileSync(join(fixtures, name), join(dir, "test", name));
	}
	for (const name of ["plugin", "skills"]) cpSync(join(root, name), join(dir, name), { recursive: true });
	copyFileSync(join(root, "herdr-plugin.toml"), join(dir, "herdr-plugin.toml"));
	copyFileSync(join(ts, "package.json"), join(dir, "package.json"));
	symlinkSync(join(ts, "node_modules"), join(dir, "node_modules"));
	return dir;
}

const userLine = (content) =>
	`\${JSON.stringify({ type: "user", message: { role: "user", content: ${content} } })}\\n`;
const transcriptHead = 'writeFileSync(join(transcripts, "t1.jsonl"), `';
const PATCHES = {
	"cli.test.ts": [["\t\t\treviews: null,\n", "\t\t\treviews: null,\n\t\t\tprReviews: null,\n"]],
	"thread-questions.test.ts": [["login  blocked  fleet/", "login  blocked · agent idle  fleet/"]],
	"threads.test.ts": [["login  working  fleet/", "login  working · agent idle  fleet/"]],
	"thread-rotate.test.ts": [
		[transcriptHead, `${transcriptHead}${userLine("`You are thread ${id} of project p1 (login), working`")}`],
	],
	"exchange.test.ts": [
		[
			transcriptHead,
			`${transcriptHead}${userLine("`You are chief-of-staff, the owner's interlocutor, in exchange session ${session}.`")}`,
		],
	],
};

function suite() {
	const dir = join(work, "e2e");
	mkdirSync(dir);
	for (const name of readdirSync(join(verifier, "e2e"))) {
		let text = readFileSync(join(verifier, "e2e", name), "utf8");
		for (const [from, to] of PATCHES[name] ?? []) {
			const count = text.split(from).length - 1;
			if (count !== 1) fail(`patch for ${name} matches ${count} times: ${JSON.stringify(from)}`);
			text = text.replace(from, () => to);
		}
		writeFileSync(join(dir, name), text);
	}
	copyFileSync(join(root, "scripts", "parity-roundtrip.mjs"), join(dir, "roundtrip.test.mjs"));
	return dir;
}

const processes = () =>
	new Map(
		sh("ps", ["-axo", "pid=,command="])
			.split("\n")
			.map((line) => line.trim().match(/^(\d+) (.*)$/))
			.filter(Boolean)
			.map(([, pid, command]) => [pid, command]),
	);

const junit = (path) =>
	[...(existsSync(path) ? readFileSync(path, "utf8") : "").matchAll(/<testcase\b([^>]*?)(\/>|>([\s\S]*?)<\/testcase>)/g)].map(
		(match) => ({
			name: match[1].match(/name="([^"]*)"/)?.[1] ?? "?",
			failed: /<failure\b/.test(match[3] ?? ""),
			skipped: /<skipped\b/.test(match[3] ?? ""),
		}),
	);

const ts = baseline();
const repo = target === "rust" ? shim(ts) : ts;
const e2e = suite();
const files = readdirSync(e2e)
	.filter((name) => /\.test\.m?[jt]s$/.test(name) && (only.length === 0 || only.includes(name)))
	.map((name) => join(e2e, name));
const expected = files.reduce((sum, file) => sum + (readFileSync(file, "utf8").match(/^\s*it\(/gm) ?? []).length, 0);
const before = processes();
const report = join(work, "e2e.xml");
say(`${target}: ${files.length} files, ${expected} cases, FLEET_REPO=${repo}`);
const run = spawnSync(
	process.execPath,
	[
		"--test",
		"--test-concurrency=1",
		"--test-reporter=spec",
		"--test-reporter-destination=stdout",
		"--test-reporter=junit",
		`--test-reporter-destination=${report}`,
		...files,
	],
	{ cwd: e2e, env: { ...process.env, FLEET_REPO: repo, FLEET_REPO_TS: ts }, stdio: "inherit", timeout: 1_800_000 },
);
await new Promise((done) => setTimeout(done, 1000));
const cases = junit(report);
const problems = [];
if (run.status !== 0) problems.push(`node --test exited ${run.status ?? run.signal}`);
if (cases.length !== expected) problems.push(`${cases.length} cases reported, ${expected} expected`);
for (const entry of cases) {
	if (entry.failed) problems.push(`failed: ${entry.name}`);
	if (entry.skipped) problems.push(`skipped: ${entry.name}`);
}
for (const [pid, command] of processes()) {
	if (!before.has(pid) && [repo, ts, work, "/fv-e2e-"].some((path) => command.includes(path))) {
		problems.push(`left running: ${pid} ${command}`);
	}
}
if (keep) say(`kept ${work}`);
else {
	sh("git", ["-C", root, "worktree", "remove", "--force", ts]);
	rmSync(work, { recursive: true, force: true });
}
say(problems.length === 0 ? `${target}: GREEN, ${cases.length} cases` : `${target}: RED\n  ${problems.join("\n  ")}`);
process.exit(problems.length === 0 ? 0 : 1);
