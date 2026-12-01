// Builds `ts-v23-populated.sqlite`: a schema v23 database written through the
// TypeScript storage API of the baseline build, one or more rows in every
// table. The Rust test `opens_ts_database` opens a copy and reads every row
// back. Regenerate (only if the TS baseline changes) with, from a checkout of
// the TypeScript tree with `node_modules` installed:
//
//   node make-ts-v23-populated.mjs <path to src/storage/db.ts> <output.sqlite>
import { rmSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";

const [source, out] = process.argv.slice(2);
if (!source || !out) {
	console.error("usage: make-ts-v23-populated.mjs <src/storage/db.ts> <output.sqlite>");
	process.exit(2);
}
const { openStorage } = await import(pathToFileURL(resolve(source)).href);
for (const suffix of ["", "-wal", "-shm"]) rmSync(`${out}${suffix}`, { force: true });

const s = openStorage(out);
const T = (n) => `2026-10-20T00:00:${String(n).padStart(2, "0")}.000Z`;

const { run } = s.beginRun(4242);
s.beginSession("s-alpha", run.id, "claude", undefined, "alpha", "chain-1", ["alpha"]);
s.beginSession("s-pane", run.id, "codex", { agentName: "t1", cwd: "/d/t1", thread: "t1" });
s.setSessionPane("s-pane", "w1", "w1:p1");
s.setSessionProcess("s-alpha", 4343, 1792146761953.25);
s.endSession("s-alpha", {
	outcome: "ok",
	exitCode: 0,
	tokens: { inputTokens: 15, cachedInputTokens: 7, outputTokens: 2 },
});
s.setPaused(true);

s.recordAsk({
	id: "a1",
	from: "alpha",
	to: "beta",
	chain: "chain-1",
	stack: ["alpha", "beta"],
	request: "what is 6 x 7?",
	sessionId: "s-alpha",
	createdAt: T(1),
	deadlineAt: T(31),
});
s.answerAsk("a1", "42", "s-pane", T(2));
s.recordAsk({
	id: "a2",
	from: "alpha",
	to: "thread:t1",
	chain: "chain-1",
	stack: ["alpha", "thread:t1"],
	request: "how far?",
	sessionId: "s-alpha",
	createdAt: T(3),
	deadlineAt: T(33),
});
s.markAskTyped("a2", T(4));

s.recordQuestion({
	id: "q1",
	from: { agent: "alpha" },
	project: "p1",
	chain: "chain-1",
	digest: "d1",
	sessionId: "s-alpha",
	text: "Ship it?",
	options: [
		{ key: "y", label: "Yes" },
		{ key: "n", label: "No" },
	],
	createdAt: T(5),
});
s.answerQuestion("q1", { key: "y", text: "go", at: T(6) });
s.recordQuestion({
	id: "q2",
	from: { thread: "t1" },
	project: "p1",
	chain: "t1",
	digest: "d2",
	sessionId: "s-pane",
	text: "Which branch?",
	options: [],
	createdAt: T(7),
});

const proposal = (id, digest, extra) => ({
	id,
	agent: "alpha",
	project: "p1",
	chain: "chain-1",
	digest,
	sessionId: "s-alpha",
	tool: "fake.post",
	args: { text: id, n: [1, 2], nested: { ok: true, none: null } },
	summary: `Post ${id}`,
	preconditions: [{ kind: "pr-head", repo: "o/r", number: 7, sha: "abc" }],
	status: "pending",
	createdAt: T(8),
	expiresAt: "2026-10-21T00:00:00.000Z",
	decision: null,
	...extra,
});
s.recordProposal(proposal("p1", "dp1", {}));
s.recordProposal(
	proposal("p2", "dp2", {
		status: "approved",
		decision: { at: T(9), via: "act" },
		preconditions: [{ kind: "ticket-updated", key: "T-1", updatedAt: T(1) }],
	}),
);
s.beginEffect("p2");
s.endEffect("p2", "done", { externalRef: "x:1" }, T(10));
s.recordProposal(proposal("m1", "dm1", { tool: "fleet.remember", preconditions: [{ kind: "pr-open", repo: "o/r", number: 8 }] }));
s.approveMemory("m1", { at: T(11), via: "cli" }, { scope: "agent", owner: "alpha", text: "remember this" });
s.recordProposal(proposal("p3", "dp3", {}));
s.decideProposal("p3", "rejected", { at: T(12), via: "cli", reason: "style", note: "tone" });

const tick = {
	id: "tick:alpha:brief:2026-10-20T10:30",
	agent: "alpha",
	trigger: "brief",
	slot: "2026-10-20T10:30",
	admittedAt: T(13),
};
s.advanceSchedule("alpha", "brief", T(13), tick);
s.endTick(tick.id, "error", "s-alpha", T(14));
s.advanceSchedule("alpha", "brief", T(15), { ...tick, id: "tick:alpha:brief:2026-10-20T11:30", slot: "2026-10-20T11:30", admittedAt: T(15) });

s.recordInterruption("proposal:p1:unknown", T(16));
s.setOwnerSeenAt(T(17));
s.recordBrief({
	id: "b1",
	since: T(0),
	until: T(18),
	createdAt: T(18),
	changes: ["alpha: 1 ticks (1 error)"],
	status: "pending",
	note: "synthesis pending",
	seenAt: T(18),
});
s.setBriefSynthesis("b1", { status: "done", synthesis: ["one", "two"], note: null });

const thread = (id, extra) => ({
	id,
	project: "p1",
	slug: id,
	repo: null,
	dir: `/d/${id}`,
	task: `task ${id}`,
	createdBy: "owner",
	...extra,
});
s.recordThread(thread("t1", { repo: "/r" }));
s.prepareThread("t1", { branch: "fleet/t1-t1", base: "origin/main" });
s.setThreadState("t1", "working", { sessionId: "s-pane" });
s.setThreadPr("t1", { number: 7, url: "https://github.com/o/r/pull/7", state: "OPEN", waiting: "review requested" });
s.setThreadReady("t1", "abc");
s.recordThread(thread("t2", { parent: "t1", model: "opus", effort: "high" }));
s.setThreadReported("t2", "working||||");
s.recordThread(thread("d1", { kind: "discussion" }));
s.setThreadState("d1", "working", {});
s.markThreadDone("d1", T(19));
s.recordThread(thread("t3", {}));
s.setThreadState("t3", "working", {});
s.resolveThread("t3", { resolution: "merged", head: "def", kept: "worktree kept: x" });

s.recordWakes("t1", [
	{ key: "t1:checks-failed:abc", rule: "checks-failed", event: "lint", cause: "lint" },
	{ key: "t1:question-answered:q1", rule: "question-answered", event: "Ship it? - go", questionId: "q1" },
	{ key: "t1:rotated:s-pane:1", rule: "rotated", event: "over", sessionId: "s-pane" },
]);
const [first] = s.pendingWakes("t1");
s.finishWake("t1", [first.id], [], "s-pane", "working");

s.recordReview({
	id: "r1",
	repo: "o/r",
	number: 7,
	head: "abc",
	url: "https://github.com/o/r/pull/7",
	title: "Add things",
	author: "bob",
	state: "waiting",
	note: null,
	seenAt: T(20),
	endedAt: null,
});
s.setReview("r1", { state: "reviewed", attempts: 1, sessionId: "s-alpha", report: "looks fine", verdict: "approve", startedAt: T(21), endedAt: T(22) });
s.recordReview({
	id: "r2",
	repo: "o/r",
	number: 8,
	head: "def",
	url: "https://github.com/o/r/pull/8",
	title: "Skip me",
	author: null,
	state: "skipped",
	note: "draft",
	seenAt: T(23),
	endedAt: T(23),
});
s.close();
