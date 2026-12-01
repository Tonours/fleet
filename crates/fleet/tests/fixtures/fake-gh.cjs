const {
	appendFileSync,
	existsSync,
	readFileSync,
	writeFileSync,
} = require("node:fs");
const { dirname, join } = require("node:path");

const dir = dirname(__filename);
appendFileSync(
	join(dir, "gh-calls.jsonl"),
	`${JSON.stringify({ argv: process.argv.slice(2), cwd: process.cwd(), env: { prompt: process.env.GH_PROMPT_DISABLED, notifier: process.env.GH_NO_UPDATE_NOTIFIER } })}\n`,
);
const statePath = join(dir, "gh-state.json");
const state = existsSync(statePath)
	? JSON.parse(readFileSync(statePath, "utf8"))
	: { prs: [] };
const argv = process.argv.slice(2);
const routed = (state.routes ?? []).find((route) =>
	route.argv.every((arg, index) => argv[index] === arg),
);
if (!routed && argv[0] === "api" && argv[1] === "graphql") {
	const number = Number(
		argv.find((arg) => arg.startsWith("number="))?.slice("number=".length) ?? 0,
	);
	const pr = (state.prs ?? []).find((item) => item.number === number);
	const nodes = (pr?.reviews ?? []).map((review) => ({
		id: review.id,
		authorAssociation: review.authorAssociation ?? "MEMBER",
		author: { __typename: review.author?.__typename ?? "User" },
	}));
	process.stdout.write(
		JSON.stringify({
			data: { repository: { pullRequest: { reviews: { nodes } } } },
		}),
	);
	process.exit(0);
}
const answer = routed ?? state;
if (routed?.once) {
	state.routes.splice(state.routes.indexOf(routed), 1);
	writeFileSync(statePath, JSON.stringify(state));
}
// `writes`: files to write when the route answers; `becomes`: the routes that
// replace the whole table from then on (GitHub's state after a write).
for (const write of routed?.writes ?? []) writeFileSync(write.path, write.text);
if (routed?.becomes) {
	state.routes = routed.becomes;
	writeFileSync(statePath, JSON.stringify(state));
}
setTimeout(() => {
	if (answer.stderr !== undefined) process.stderr.write(answer.stderr);
	process.stdout.write(answer.stdout ?? JSON.stringify(state.prs ?? []));
	process.exitCode = answer.exit ?? 0;
}, answer.delayMs ?? state.delayMs ?? 0);
