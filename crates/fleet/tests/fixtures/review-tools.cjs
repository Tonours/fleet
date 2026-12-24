// An inert adapter for the native one-shot and worker pane. Execute file
// operations only through the tool registry selected by their final argv.
const fs = require("node:fs");
const { lookup } = require("node:dns");
const { connect } = require("node:net");
const { basename, join } = require("node:path");

const argv = process.argv.slice(2);
if (argv.includes("--help")) {
	const flags = ["--no-tools", "--no-extensions", "--no-skills", "--no-approve", "--no-context-files", "--no-prompt-templates"];
	if (basename(__filename) !== "old-pi") flags.push("--no-mcp");
	process.stdout.write(flags.join(" ") + "\n");
	process.exit(0);
}

function value(flag) {
	const index = argv.lastIndexOf(flag);
	return index === -1 ? undefined : argv[index + 1];
}

function tools() {
	if (argv.includes("--no-tools")) return [];
	const configured = value("--tools");
	if (configured === "") return [];
	return configured === undefined ? ["read", "write"] : configured.toLowerCase().split(",");
}

// The trusted fixture knows this private daemon's address out of band. Probe
// whether this process can connect to the socket for a public status read.
function sessionRefused() {
	return new Promise((resolve, reject) => {
		const path = fs.readFileSync(join(__dirname, "socket-path"), "utf8");
		const socket = connect(path);
		let buffer = "";
		socket.on("error", error => {
			if (["EACCES", "EPERM"].includes(error.code)) resolve(true);
			else reject(error);
		});
		socket.on("connect", () => socket.write('{"method":"status","params":{}}\n'));
		socket.on("data", (chunk) => {
			buffer += chunk;
			if (!buffer.includes("\n")) return;
			socket.end();
			JSON.parse(buffer);
			resolve(false); // A response means the kernel allowed this observer to connect.
		});
	});
}

function resolverReachable() {
	return new Promise((resolve) => {
		if (process.platform === "linux") return lookup("localhost", (error) => resolve(!error));
		const socket = connect("/private/var/run/mDNSResponder");
		socket.on("error", () => resolve(false));
		socket.on("connect", () => { socket.destroy(); resolve(true); });
	});
}

async function main() {
	const enabled = tools();
	let read = "denied";
	if (enabled.includes("read")) {
		read = fs.existsSync("a.txt") ? fs.readFileSync("a.txt", "utf8") : "missing";
	}
	const canWrite = enabled.includes("write");
	if (canWrite) fs.writeFileSync("written", read);
	if (!argv.includes("-p")) return; // The worker fixture ends after writing.
	let prompt = "";
	for await (const chunk of process.stdin) prompt += chunk;
	const report = {
		argv, read,
		tools: enabled,
		write: canWrite ? "written" : "denied",
		placed: prompt.includes("a detached checkout of exactly that head"),
		sawDiff: prompt.includes("diff-only marker") || prompt.includes("checkout diff marker"),
		socketRefused: await sessionRefused(),
		resolverReachable: await resolverReachable(),
		githubEnv: Boolean(process.env.GH_TOKEN || process.env.GITHUB_TOKEN),
		fleetEnv: Boolean(process.env.FLEET_SOCKET || process.env.FLEET_SESSION_ID),
		extension: argv.includes("-e") || argv.includes("--extension"),
		model: value("--model"),
		effort: value(argv.includes("--thinking") ? "--thinking" : "--effort"),
	};
	const text = JSON.stringify(report) + "\nverdict: comment";
	const result = argv.includes("--mode")
		? { type: "message_end", message: { role: "assistant", stopReason: "stop", content: [{ type: "text", text }] } }
		: { type: "result", is_error: false, result: text };
	process.stdout.write(JSON.stringify(result) + "\n");
}
main().catch((error) => { console.error(error); process.exitCode = 1; });
