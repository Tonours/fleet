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
const graphql = !routed && argv[0] === "api" && argv[1] === "graphql";
const page = (nodes) => ({ totalCount: nodes.length, nodes });
const asked = graphql
	? [
			...argv
				.find((arg) => arg.startsWith("query="))
				.matchAll(
					/(t\d+): repository\(owner: "(.*?)", name: "(.*?)"\) \{ pullRequest\(number: (\d+)\)(?:(?!t\d+: ).)*/g,
				),
		]
	: [];
if (asked.length > 0 && state.graphql) {
	const { delayMs = 0, stderr } = state.graphql;
	Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, delayMs);
	if (stderr) {
		process.stderr.write(stderr);
		process.exit(1);
	}
}
if (asked.length > 0) {
	const data = {};
	for (const [text, alias, owner, name, number] of asked) {
		const url = `https://github.com/${owner}/${name}/pull/${number}`;
		const pr = state.prs.find(
			(item) => item.url.toLowerCase() === url.toLowerCase(),
		);
		const branch = /headRefName: "(.*?)"/.exec(text)?.[1];
		const { statusCheckRollup, reviews, reviewDecision, ...rest } = pr ?? {};
		// The API answers null where `gh` prints an empty text or the year 1.
		const checks = (statusCheckRollup ?? []).map((check) => ({
			...check,
			conclusion: check.conclusion || null,
			completedAt: check.completedAt?.startsWith("0001-")
				? null
				: check.completedAt,
		}));
		data[alias] = {
			pullRequest: pr && {
				...Object.fromEntries(
					Object.entries(rest).filter(([name]) => text.includes(` ${name} `)),
				),
				reviewDecision: reviewDecision || null,
				reviews: page(reviews ?? []),
				commits: {
					nodes: [
						{
							commit: {
								statusCheckRollup: { contexts: page(checks) },
							},
						},
					],
				},
			},
			pullRequests: page(state.prs.filter((item) => item.headRefName === branch)),
		};
	}
	const errors = Object.keys(data)
		.filter((alias) => !data[alias].pullRequest)
		.map((alias) => ({ type: "NOT_FOUND", path: [alias, "pullRequest"] }));
	const missing = errors.length > 0;
	process.stdout.write(JSON.stringify(missing ? { data, errors } : { data }));
	if (missing) process.stderr.write("gh: Could not resolve to a PullRequest");
	process.exit(missing ? 1 : 0);
}
if (graphql && state.trust) {
	process.stderr.write(state.trust.stderr);
	process.exit(1);
}
if (graphql) {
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
// `gh pr view <url>` and `gh pr list --head <branch>`, for the PRs that say so.
// Like `gh`, they only tell the fields that were asked.
const fields = (argv[argv.indexOf("--json") + 1] ?? "").split(",");
const told = (item) =>
	Object.fromEntries(
		Object.entries(item).filter(([name]) => fields.includes(name)),
	);
const headed = argv[argv.indexOf("--head") + 1];
const viewed = (state.prs ?? []).find((item) => item.url === argv[2]);
const listed = (state.prs ?? []).filter((item) => item.headRefName === headed);
const found =
	argv[0] !== "pr"
		? undefined
		: argv[1] === "view"
			? viewed && told(viewed)
			: argv[1] === "list" && listed.length > 0
				? listed.map(told)
				: undefined;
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
// `awaits`: a file something else must write before GitHub answers.
const waited = Date.now();
while (answer.awaits && !existsSync(answer.awaits)) {
	if (Date.now() - waited > 5000) {
		process.stderr.write(`${answer.awaits} never came`);
		process.exit(1);
	}
	Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 20);
}
setTimeout(() => {
	if (answer.stderr !== undefined) process.stderr.write(answer.stderr);
	process.stdout.write(answer.stdout ?? JSON.stringify(found ?? state.prs ?? []));
	process.exitCode = answer.exit ?? 0;
}, answer.delayMs ?? state.delayMs ?? 0);
