"use strict";
const { appendFileSync } = require("node:fs");

const app = process.env.FAKE_AGENT_APP ?? "fake-agent";
const log = process.env.FAKE_AGENT_LOG;
const RESETS = new Set(["/clear", "/new"]);
const PASTE_START = "\x1b[200~";
const PASTE_END = "\x1b[201~";

let work;
let dialogOnEsc = false;

function record(entry) {
	if (log) appendFileSync(log, `${JSON.stringify({ pid: process.pid, ...entry })}\n`);
}

function report(state, kind) {
	const fields = [`state=${state}`, `app=${app}`];
	if (kind) fields.push(`kind=${kind}`);
	process.stdout.write(`\x1b]7501;${fields.join(":")}\x1b\\`);
}

function show(line) {
	process.stdout.write(`${line}\r\n`);
}

function finish(state = "idle") {
	work = undefined;
	report(state, state === "blocked" ? "permission" : undefined);
}

function act(prompt) {
	record({ prompt });
	if (RESETS.has(prompt) && process.env.FAKE_AGENT_RESET === "stall") {
		show("reset");
		return;
	}
	report("working");
	if (RESETS.has(prompt)) {
		show("reset");
		return finish();
	}
	const [mode, ...rest] = prompt.split(" ");
	const argument = rest.join(" ");
	switch (mode) {
		case "reply":
			show(argument);
			return finish();
		case "env":
			show(`${argument}=${process.env[argument] ?? ""}`);
			return finish();
		case "work":
			work = setTimeout(() => {
				show("worked");
				finish();
			}, Number(argument));
			return;
		case "dialog":
			dialogOnEsc = true;
			work = setTimeout(() => {
				show("worked");
				finish();
			}, Number(argument));
			return;
		case "block":
			return finish("blocked");
		case "exit":
			finish("done");
			return setTimeout(() => process.exit(0), 50);
		default:
			show(prompt);
			return finish();
	}
}

function escape() {
	record({ key: "esc" });
	if (!work) return;
	clearTimeout(work);
	show(dialogOnEsc ? "dialog" : "interrupted");
	finish(dialogOnEsc ? "blocked" : "idle");
}

let pending = "";
let line = "";
let pasting = false;
function feed(text) {
	pending += text;
	for (;;) {
		if (pasting) {
			const end = pending.indexOf(PASTE_END);
			if (end === -1) return;
			line += pending.slice(0, end);
			pending = pending.slice(end + PASTE_END.length);
			pasting = false;
			continue;
		}
		if (pending.startsWith(PASTE_START)) {
			pending = pending.slice(PASTE_START.length);
			pasting = true;
			continue;
		}
		if (pending.startsWith("\x1b[")) {
			const sequence = /^\x1b\[[0-9;?]*[ -\/]*[@-~]/.exec(pending);
			if (!sequence) return;
			pending = pending.slice(sequence[0].length);
			continue;
		}
		if (pending.length === 0) return;
		const character = pending[0];
		pending = pending.slice(1);
		if (character === "\x1b") escape();
		else if (character === "\x03") process.exit(130);
		else if (character === "\r" || character === "\n") {
			const prompt = line.trim();
			line = "";
			if (prompt) act(prompt);
		} else line += character;
	}
}

record({ started: process.argv.slice(2), cwd: process.cwd() });
if (process.stdin.isTTY) process.stdin.setRawMode(true);
process.stdin.setEncoding("utf8");
process.stdin.on("data", feed);
show(`${app} ready`);
if (process.env.FAKE_AGENT_START === "blocked") finish("blocked");
else if (process.env.FAKE_AGENT_START !== "silent") finish("idle");
