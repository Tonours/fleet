# Configuration

Your whole configuration lives in one folder, `~/.config/fleet/` (or `FLEET_CONFIG_DIR`): the daemon settings, one file per agent, one per project, one per automation.

```
~/.config/fleet/
├── fleet.toml              daemon settings
├── agents/<name>.md        one file per agent
├── projects/<slug>.md      one file per project
└── automations/<name>.md   one file per automation, optional
```

The daemon loads it once, at start. It refuses unknown keys, and every path must be absolute. In `agents/`, `projects/` and `automations/`, a hidden entry is skipped silently, and a file that does not end in `.md`, or a folder, is skipped with one `skipping <file>` line in the log per process (a name ending in `.MD` is refused); a `.md` file that does not parse still refuses the load. A configuration that does not load keeps the daemon down, and the log says why.

## fleet.toml

launchd gives the daemon no shell, so you spell out binaries and homes:

```toml
timezone = "Europe/Paris"

[binaries]
node = "/opt/me/.local/share/fnm/aliases/default/bin/node"
herdr = "/opt/homebrew/bin/herdr"
git = "/usr/bin/git"
gh = "/opt/homebrew/bin/gh"
claude = "/opt/me/.local/bin/claude"

[homes]
claude = "/opt/me/.claude-work"

[sources]
routines = "/opt/me/.claude/state/routines"
# review-watch = "/opt/me/.review-watch"

[council]
verify-fixes = "/verify-fixes"

[reviews]
agent = "reviewer"
trusted-requester-ids = ["U_kgDOB_example"]

[github]
orgs = ["acme"]

[host]
idle = [["/usr/sbin/ioreg", "-c", "IOHIDSystem", "-d", "4"]]
```

| Key | Required | Meaning |
| --- | --- | --- |
| `timezone` | yes | IANA zone of the schedule slots and of the board's times. |
| `binaries.node` | no | On macOS, setup preserves a valid legacy Node path on the launchd service's `PATH`. Otherwise setup tries the previous service's `PATH`, then discovery. Fleet itself does not require Node. |
| `runtime` | no | `"herdr"` (default) or `"hc"`, the runtime fleet runs panes on. See [herdr-core](hc.md). |
| `binaries.herdr` | with `runtime = "herdr"` | The herdr executable. Optional with `runtime = "hc"`; when set, it is checked. |
| `binaries.hc` | with `runtime = "hc"` | The `hc` (herdr-core) executable. |
| `binaries.herdr-app` | no | The herdr desktop app's CLI. With `runtime = "hc"`, jumping to a session focuses its terminal there. |
| `binaries.git` | no | Defaults to `/usr/bin/git`. Threads need git 2.18 or later. |
| `binaries.gh` | no | Lets threads follow their PRs, sleep and wake. Required by `reviews.agent`. |
| `binaries.claude`, `.codex`, `.pi` | when used | Required once an agent or a project runs that harness. |
| `homes.claude`, `.codex`, `.pi` | no | The harness home, when your shell moves it. See [Harness homes](#harness-homes). |
| `sources.routines` | no | The folder of the routines' run records (`~/.claude/state/routines` by default in etabli, which writes them). An absolute path. See [The routines view](operations.md#the-routines-view). Refused at load while `report` is in `[slack] mute` or `digest`: a routine alert is always its own message ([Routine alerts](slack.md#routine-alerts)). |
| `sources.review-watch` | no | Absolute path of the review watcher's data folder, which holds `state.json`, `mode`, `paused` and an `owners` file. `owners` lists, one per line, the GitHub orgs or users whose PRs the watcher follows (lower-cased, at most 4096 bytes). There is no default: with `owners` missing or empty, `fleet review` refuses every PR, and it refuses a PR whose owner is not listed. `fleet context` serves the watcher's PRs (`source = "watcher"`, `watchers` lists its health), and `fleet review` on another author's PR requests you as reviewer on GitHub. Refused next to `reviews.agent`. See [Agents](agents.md#review-watch). |
| `council.auto-verdict` | no | Default `false`. Let the configured work plugin approve or request changes on Slack council reviews and follow-ups, a review you ask for on a PR you already approved included: a blocking finding then replaces your approval. Requires the local council runner with `--fleet-head` support. Remove `council.verify-fixes` because the runner already selects verification. Remove this key before installing a Fleet version without this option. |
| `council.verify-fixes` | no | The skill a Slack review runs on a PR whose earlier commit its account already reviewed. After it, the worker resolves on GitHub the review threads opened by its own account that the skill reported closed at the head; every other thread stays open. A non-empty string such as `/verify-fixes`. Unset: the review runs no such step. The former `council.marker` key is accepted and ignored. |
| `reviews.agent` | no | The agent that reviews the PRs awaiting yours. Requires `reviews.trusted-requester-ids`. See [Agents](agents.md#fleets-own-reviews). |
| `reviews.trusted-requester-ids` | with `reviews.agent` | Stable GitHub user node IDs allowed to authorize native model reviews. Find your ID with `gh api graphql -f 'query={viewer{id}}' --jq .data.viewer.id`. Logins are not accepted because they can be renamed. |
| `github.orgs` | no | GitHub owners (organizations or users, each 1 to 39 letters, digits or `-`, listed once without case) fleet's automatic PR work is limited to, compared without case: `Acme` matches `acme/server`. Outside them, a PR gets no [Your PRs](slack.md#your-prs) notice, automation rule, [recap](slack.md#pr-recap) line, and `reviews.agent` does not review it; fleet does not search its repo, so the board's PR list leaves it out too. The same scope applies to the Desktop PR inspector, review history, watcher, follow-ups and new review requests. Fleet filters before applying search and page limits. Explicit CLI commands (`fleet review <url>`), incoming Slack requests and buttons, and a thread's own PR wakes keep their separate rules. Unset or empty: every org. Takes effect at the daemon's restart; work already queued then (e.g. a digest line) finishes once. |
| `binaries.curl`, `.security` | no | Default to `/usr/bin/curl` and `/usr/bin/security`. Used by `[linear]` and `[slack]`. |
| `linear.agent`, `.project` | with `[linear]` | The triage agent (Claude or Pi) and the intake project (no repos). Turns on the [Linear intake](linear.md). |
| `linear.keychain` | no | The Keychain service of the Linear key. Defaults to `fleet-linear`. |
| `slack.owner` | with `[slack]` | Your Slack member ID (`U…`). Turns on [Slack](slack.md). |
| `slack.channel` | no | A channel ID (`C…`) the bot posts to and listens in, instead of your DM. Your DM still works. |
| `slack.tech_pr_channel` | no | Channel Fleet reads to know which of your PRs are announced; with this setting alone it posts there only in an announcement's thread: the [fixed notice](slack.md#review-fixed-notice), and the reactions and verdict reply of a review you ask for. Defaults to disabled; see [PR announcement channel](slack.md#pr-announcement-channel). |
| `slack.fixed_notice` | no | `false` stops telling a reviewer their feedback is fixed ([Review fixed notice](slack.md#review-fixed-notice)). Defaults to `true`. |
| `slack.fixed_notice_text` | no | The text of that notice, one line of 1 to 200 characters, Slack emoji codes allowed. Defaults to `Fixed :white_check_mark:`. |
| `slack.users` | no | A table of GitHub login to Slack member ID (`U…`), e.g. `[slack.users]` `alice = "U0ALICE"`: who the fixed notice DMs, before any email lookup. Logins are case-insensitive. |
| `slack.bot_keychain`, `.app_keychain`, `.user_keychain` | no | The Keychain services of the bot, app and optional user tokens. Default to `fleet-slack-bot`, `fleet-slack-app` and `fleet-slack-user`. The user token only removes your :eyes: after an [eyes reaction](slack.md#review-from-your-eyes-reaction) started a review. |
| `slack.review_followup` | no | Enables [technical follow-up](slack.md#follow-up-on-your-own-pr) on newly confirmed requests. Defaults to `false`. Restart on change. |
| `slack.review_request_channel` | no | Channel for an explicitly confirmed [first Slack review request](slack.md#first-review-request). Disabled by default. May explicitly name the announcement channel. |
| `slack.review_reaction_channels` | no | An array of channel IDs, besides `slack.tech_pr_channel`, where your :eyes: reaction on a message with PR links starts its reviews. Defaults to none. See [Review from your eyes reaction](slack.md#review-from-your-eyes-reaction). |
| `slack.quiet` | no | `"HH:MM-HH:MM"` in `timezone`, may wrap midnight, two different times. Holds new event and progress notices during the window, except `blocked`; questions, owner proposals, unknown effects and review failures post immediately, and Slack-requested review verdicts stay in their thread ([Slack](slack.md#quiet-mute-and-digest)). |
| `slack.mute`, `.digest` | no | Lists of notice classes: `pr-ready`, `feedback`, `red`, `conflict`, `ended`, `approved`, `idle`, `thread`, `ticket`, `budget`, `spend`, `report`, `progress`. `mute` never posts them, `digest` gathers them into one message, except `progress`, which can only be muted. `question`, `proposal`, `unknown`, `blocked`, `review-failed` and `autofix-stopped` are refused: they need the owner. |
| `slack.digest_at` | no | `"HH:MM"` or an array of one or two distinct `"HH:MM"` times in `timezone`, e.g. `["09:00", "17:00"]`. Each elapsed slot posts its pending digest once, with catch-up after sleep. Defaults to `"09:00"`. |
| `slack.recap_at` | no | An array of one to four `"HH:MM"` times in `timezone`, from `03:00` to `20:59`, at least 60 minutes apart, e.g. `["09:00", "14:00", "17:00"]`. Turns on the [PR recap](slack.md#pr-recap) on working days. Refused without `slack.tech_pr_channel`, when `slack.channel` equals it, or with `report` in `slack.mute` or `slack.digest`. Defaults to off. |
| `slack.progress` | no | `true` posts one live message per thread. Defaults to `false`. |
| `slack.agent` | no | `true` enables the Slack agent container's status and viewed-channel context. Defaults to `false`. Requires the app changes and validation in [Agent container](slack.md#agent-container). |
| `slack.review_project`, `.investigate_project` | no | A project slug. Where a [review asked in a mention](slack.md#commands-in-a-mention) runs when no project lists its repo, and where an investigation runs when it cites no listed repo or mapped ticket (an investigation falls back to `review_project` too). |
| `slack.silent_after` | no | A whole number of minutes, 30 to 1440. Turns on the [dead-man warning](slack.md#dead-man-warning). |
| `alerts.thread_tokens_per_day` | no | A whole number of tokens, `0` or more. Once per local day, a thread whose fresh tokens since local midnight (input without cache reads, plus output) pass it raises one `spend` event: a herdr notification and a Slack message that you can dismiss. It stops and throttles nothing. Defaults to `5000000`; `0` turns the alert off. See [ADR 0043](adr/0043-thread-spend-alert.md). |
| `host.idle` | no | Where your idle time is read. See [Owner idle on a remote Mac](#owner-idle-on-a-remote-mac). |
| `profiles.<name>` | no | A named harness profile: `kind` (required), optional `model`, `effort`, `args`, `contextLimit` and `fallback`. See [Profiles](#profiles). |

Every binary must be an executable file. Run setup again after you change `[binaries]` by hand, since the launchd plist puts their folders on the daemon's `PATH`.

### Profiles

A profile names a harness, so moving a role from Claude to Pi is a one-line edit:

```toml
[profiles.claude-deep]
kind = "claude"
model = "claude-opus-5-5"
effort = "high"

[profiles.pi-glm]
kind = "pi"
model = "zai/glm-5.3"
effort = "high"
args = ["--no-extensions"]
```

- The name matches `[a-z][a-z0-9-]*`. Its `kind` needs its `[binaries]` entry.
- `effort` matches `^[a-z]{1,16}$`. It becomes `--effort` for Claude, `--thinking` for Pi and `-c model_reasoning_effort=` for Codex, after `args`.
- Codex deprecates `-c`/`--config` and limits it to legacy configuration keys. The two keys fleet sets (`model_reasoning_effort` and `check_for_update_on_startup`) are on that list today. A `-c` key of your own in a Codex profile's `args` outside the list is rejected by Codex.
- A Pi `model` names its provider: `zai/glm-5.3`.
- `contextLimit` is optional, a whole number of tokens from 4000 to 2000000: the context size at which an exchange or thread on this profile rotates ([Threads](threads.md#rotation)). It is also accepted in an inline `harness` or `threadHarness`. An exchange uses the limit of its `paneProfile` if set. Without it the limit is 150000 tokens, or 40000 for a Pi profile on a local provider (`ollama`, `lmstudio`, `llamacpp`, `llama-cpp`, `llama.cpp`, `mlx`, `vllm` or `local`).
- An agent's `harness` and a project's `threadHarness` take a profile name instead of the inline form: `threadHarness: pi-glm`. An unknown name is a load error.
- `fleet thread start --profile <name>` and `fleet thread handover --profile <name>` run a thread on a profile, with its model and args ([Threads](threads.md#hand-a-worker-over)).
- `fallback = ["pi-glm", "pi-kimi"]` names the profiles a thread on this one moves to when its turn stops on a usage limit ([Threads](threads.md#a-fallback-profile)). Each must be another profile, listed once.

For opt-in coordinator quota fallback, merge the [coordinator profile fragment](coordinator-profiles.toml) into `fleet.toml`. It names a Sonnet medium primary and a Pi `zai/glm-5.3` high fallback. Keep the project's `threadHarness` unchanged: it also supplies worker defaults. See the [coordinator example](threads.md#coordinator-quota-fallback). This fragment changes no running session until explicitly selected with `--profile`; credentials and provider availability must already work.

The fragment also defines opt-in `worker-opus-medium` and `worker-sonnet`
profiles, both at medium effort. Selecting either explicitly chooses its model;
merging the fragment alone changes no worker model. If only effort should
change for a Claude project's future workers and discussions, keep its existing
model and settings and add `"--effort", "medium"` to `threadHarness.args`:

```yaml
threadHarness:
  kind: claude
  args: ["--effort", "medium", "--settings", "/absolute/path/thread-settings.json"]
```

Do this only for `kind: claude`, without an existing `--effort` or
`--effort=...`, and before any `--` separator. For other harnesses use their
own flags or a named profile. Verify the fragment's binary kinds (including Pi
for `coordinator-glm`) are configured before merging. Apply manual edits with
`fleet restart` after checking no one-shot is running; pane sessions survive.
Running one-shots are terminated mid-turn (`daemon-stopped`) and must be launched
again after restart. Keep a backup, validate the complete
configuration and restore on refusal. `config put` validates and applies one file at a time.
After reload, verify `config show` and a new session's launch arguments;
already-running sessions retain their original arguments.

A thread keeps the profile's name, not a copy. Edit the profile and restart: each live thread naming it gets the new kind at start, and its next new session runs the new model and args. A thread whose profile changed kind also drops the `--model` and `--effort` it was given for the old kind. A session already running keeps its own until it ends. A thread whose profile was removed keeps its last kind and drops the name, and the daemon logs it.

The Claude Chief's **pane** adds coordination context defaults before its own
arguments, and grants editing only its exact continuation-note path. Its
one-shots and specialist exchanges keep their configured profiles. See
[Chief startup context](interlocutor.md#the-exchange) for the tool surface,
skill-list budget, explicit overrides and rollout limits. No global model,
effort, permission-mode or user-settings file is rewritten.

### Relay

```toml
[relay]
adversaries = ["glm-xhigh", "opus-medium"]
```

`adversaries` names, in order, the profiles a [relay thread](threads.md#the-relay) may run as its plan adversary. Each must be in `[profiles]`, listed once. The relay takes the first profile with a binary whose model family conflicts with none of the thread's authors, and runs it with fixed arguments whatever its `args`: Claude read-only with `--tools Read,Glob,Grep` and no MCP server or settings, Pi read-only with `--tools read,grep,find,ls` and no extension, MCP or skill, Codex with `--dangerously-bypass-approvals-and-sandbox` (its read-only sandbox never gated MCP tools or owner configuration, so a Codex adversary keeps full authority: its MCP servers, writes and network); only its `effort` is kept. `fleet thread start --implement-profile` is refused when no profile of the list has a family other than the plan profile's. The [relay profile fragment](relay-profiles.toml) defines plan, implement and adversary profiles to merge into `fleet.toml`; restart the daemon after the edit.

## Agents

`agents/<name>.md` is YAML frontmatter, then the agent's role:

```markdown
---
harness: { kind: claude, model: sonnet }
allow: ["Bash(fleet:*)"]
triggers:
  - { id: morning, kind: schedule, cron: "30 8 * * 1-5", catchUp: latest }
canAsk: [pr-shepherd]
---
You are the morning reviewer. Read the fleet state with `fleet context` and ask pr-shepherd about open reviews.
```

| Key | Meaning |
| --- | --- |
| `harness` | A [profile](#profiles) name, or `kind` (`claude`, `codex` or `pi`), optional `model` and `args`, passed to the harness as given. The interlocutor's args also decide whether it may approve ([The interlocutor's harness](#the-interlocutors-harness)). |
| `paneProfile` | Optional [profile](#profiles) name used for the agent's exchange pane, including rotations. One-shots still use `harness`. The agent's `allow` list applies to both profiles. |
| `allow` | Optional. The tools and commands its sessions may run, in Claude permission syntax: `Bash(<command>)`, `Bash(<prefix>:*)`, `Edit(//<folder>/**)` or a tool name (`mcp__linear__get_issue`). `Edit(//<folder>/**)` lets `Write` and `Edit` create or change files under one absolute folder and nowhere else, for example a specialist's task files for `fleet thread start --task-file`. Write the folder as its real path (on macOS `/tmp` is `/private/tmp`), with no glob character (`*`, `?`, `[`, `]`, `{`, `}`, `\`), no `(`, `)` or `,`, no space but the ASCII one, and no `.` or `..`. A bare `Write` lets a Claude agent write anywhere on the disk. Claude gets it as `--allowedTools`. On Pi, fleet-guard asks `fleet hook` about every tool call and denies what the list does not allow; `Read`, `Grep`, `Glob` and `LS` stay allowed, as on Claude. Under `Edit(//<folder>/**)`, a Pi write passes only for an absolute path strictly inside the folder, with no `.`, `..` or empty part, no space but the ASCII one, and no symlink anywhere on the path, the folder, its parents and the file included. A Bash command matches only when it is one plain command: no `;`, `&`, `|`, redirection, grouping, newline, or `$` and backtick outside single quotes. A bare `Bash` is refused, and other Claude forms (`Bash(cmd *)`, `mcp__server`) match only literally on Pi, so they deny there. Refused on Codex, where nothing enforces it. It belongs to the agent, so switching its `harness` keeps it. It bounds the agent's own session only: a `fleet thread` or `fleet ask` it runs starts a session with that session's own authority. |
| `project` | Optional project slug. Its ticks and asks then run in that project's folder. |
| `triggers` | `schedule` triggers: an `id`, a five-field `cron` in `timezone`, and `catchUp: latest` (the default, runs the last missed slot) or `skip`. Each schedule can also have a single-line `description` of up to 200 characters. `poll` triggers are accepted and admit nothing. `inbound` triggers are refused. The id `events` is reserved for a specialist's [event ticks](agents.md#event-wakes). |
| `tools`, `autonomy` | Effect tools and their level (`observe`, `prepare`, `propose` or `act`, `prepare` by default). No effect tool is built in, so leave them out. |
| `canAsk` | The agents it may `fleet ask`. The graph must have no cycle, except two specialists that list each other. |
| `slack` | Optional boolean, `false` by default. `true` posts the text of each tick that ends `ok` to [Slack](slack.md#agent-reports) as a report. |
| `specialist` | Optional. Makes the agent a [specialist](agents.md#specialists): `repos`, the GitHub repos it owns (`owner/name`, none for a generalist), `routing`, its one-line routing description (at most 200 characters), and `exchange`, `true` to keep an [exchange](agents.md#its-exchange) pane open for it (default `false`: only the chief has a pane). A specialist needs `allow`, so it cannot run on Codex. `chief-of-staff` cannot be one, a repo has at most one specialist, and a specialist's name has at most 32 characters, since it names its [exchange](agents.md#its-exchange) pane. |
| `name` | Optional. When given, it must match the file name. |

After changing `paneProfile` or the profile it names, restart Fleet. A running exchange pane keeps its launch profile until its next rotation, then Fleet relaunches it with the new profile. `fleet topo` shows the pending relaunch.

### The interlocutor's harness

Setup writes `agents/chief-of-staff.md` with the harness that lets the exchange and the decider's one-shot runs call the owner's commands:

```yaml
harness: { kind: claude, model: sonnet, args: ["--effort", "medium", "--permission-mode", "default"] }
allow: ["Bash(fleet status:*)", "Bash(fleet context:*)", "Bash(fleet ask:*)", "Bash(fleet ask-result:*)",
    "Bash(fleet answer:*)", "Bash(fleet thread:*)", "Bash(fleet project:*)", "Bash(fleet config:*)",
    "Bash(fleet approve:*)", "Bash(fleet answer-question:*)", "Bash(fleet reject:*)", "Bash(fleet settle:*)",
    "Bash(fleet escalate:*)", "Bash(fleet topo:*)", "Bash(fleet pause:*)", "Bash(fleet resume:*)",
    "Bash(fleet review:*)", "Bash(fleet fresh:*)", "Bash(fleet restart:*)", "Bash(fleet jump:*)",
    "Bash(fleet question:*)", "Bash(fleet remember:*)", "Bash(fleet job:*)", "Bash(fleet queue:*)",
    "Bash(gh pr view:*)", "Bash(gh pr diff:*)", "Bash(gh pr checks:*)", "Bash(gh issue view:*)",
    "mcp__claude_ai_Linear__get_issue", "mcp__claude_ai_Linear__list_comments",
    "mcp__claude_ai_Linear__list_issues", "mcp__claude_ai_Linear__get_project",
    "mcp__claude_ai_Linear__get_document", "mcp__linear__get_issue", "mcp__linear__list_comments",
    "mcp__linear__list_issues", "mcp__linear__get_project", "mcp__linear__get_document"]
```

To run the chief on Pi, change `harness` to a Pi profile. With `allow`, its one-shot runs (the decider, a Slack message) obey that list through fleet-guard; without it, its other runs keep every tool, under the polling rule only, while a Slack run of the owner's own message gets a fixed list: the read-only `fleet` commands (`status`, `context`, `topo`, `ask-result`, `queue`, `thread cost`), the four a Slack run of the owner's own message may call (`thread start`, `ask thread`, `thread steer`, `review`), read-only `gh pr` and `gh issue` commands, `codemode` and the read-only `linear` MCP tools, each MCP call inside a script still checked against the list. The router, watchdog and Acting Ahead stay refused. A mention or a viewed-channel run has no tool and no guard at all ([Slack](slack.md#mention-fleet-anywhere)). Pi's built-in MCP names a tool as Claude does, `mcp__<server>__<tool>`, so the chief's Linear entries apply on Pi when its Linear server is named `linear`. Pi reaches a server through `codemode` scripts by default: add `codemode` to `allow`, and each MCP call inside a script is still checked against the list. If your Pi uses pi-mcp-adapter instead (`-builtin:mcp` in its settings), its `mcp` proxy and `mcp_script` reach every server through one tool: they are denied unless listed, and listing one opens them all. The exchange pane runs on Pi too, and rotates with `/new`.

`--permission-mode default` overrides a global `bypassPermissions`. The list runs the fleet commands without a prompt, the owner's commands included, and lets the chief read a GitHub PR (its body, comments, diff and checks) or issue with `gh`, and Linear issues, comments, projects and documents through the claude.ai Linear connector or a Linear MCP server named `linear`. Its direct GitHub and Linear tools are read-only: `gh api`, which can write, stays off the list. `fleet review` still writes through the daemon: on another author's PR with `review-watch`, it requests you as the GitHub reviewer. A one-shot run (the decider, a Slack message, a mention) has no one to answer a prompt, so a tool missing from the list is refused. No ask rule or lock stands in front of a decision ([The interlocutor](interlocutor.md#what-it-may-do)).

Setup keeps an existing `agents/chief-of-staff.md` and never rewrites it, so a file written by an earlier setup lacks the tools added since (`escalate`, `topo`, `settle`, `review`, `job` and `queue`). A file that carries the list in `args` after `--allowedTools` still works on Claude. Edit the file, then load it with `fleet config put agents/chief-of-staff.md --from <path>`. The interlocutor cannot touch its own file.

That file is the interlocutor. [Agents](agents.md) covers ticks and asks.

## Projects

`projects/<slug>.md` is frontmatter, then the instructions every thread of the project gets:

```markdown
---
goal: Ship the gateway's v2 API.
dir: /opt/me/work/.fleet/gateway
repos: [/opt/me/work/gateway]
threadHarness: { kind: claude, model: sonnet, args: ["--permission-mode", "acceptEdits", "--allowedTools", "Bash(fleet:*)", "Bash(git:*)", "Bash(gh:*)"] }
rules: { review-commented: false }
---
Tests: `pnpm test`. Commits: conventional, lowercase imperative subject.
```

| Key | Meaning |
| --- | --- |
| `goal` | One line. |
| `dir` | The project's folder. It holds `threads/`, `discussions/` and `reports/`. Keep it outside the repositories. When it holds whitespace, repo threads' worktrees go to `~/.local/share/fleet/threads/<project>/` instead ([Threads](threads.md#what-happens)). |
| `repos` | The repositories threads may work in. Each needs an `origin` whose `HEAD` is set: `git remote set-head origin --auto`. |
| `threadHarness` | Like an agent's `harness`, for the project's threads and discussions. A thread started or handed over with another `--harness` runs that harness bare, with no model or args of this profile; `--profile` runs a named profile with its own ([Threads](threads.md#hand-a-worker-over)). |
| `followUpProfile` | A `[profiles]` name for PR follow-up sessions: a wake whose rules are all `review-commented`, `checks-failed` or `checks-passed`, and a fix thread started from a PR event. Off when absent. An unknown name is a load error. See [Threads](threads.md#a-pr-follow-up-profile). |
| `relay` | `{ planProfile: <name>, implementProfile: <name>, go: auto\|owner }`: a code thread started with no `--profile`, `--harness`, `--model`, `--implement-profile`, `--pr`, `--plan` or `--discussion` runs as a [relay](threads.md#a-project-relay) on these two `[profiles]` names. `go` defaults to `owner`; `auto` hands the plan over without asking once the adversary approves it, or after its second contest with its findings. Off when absent. An unknown name is a load error, and both names must differ. |
| `rules` | Turns off a wake: `checks-failed`, `checks-passed`, `review-commented`, `question-answered`, `worker` or `idle-ladder` (the [idle ladder](threads.md#idle-ladder)). All are on by default. See [Threads](threads.md#sleep-and-wake). |
| `canAsk` | Checked like an agent's. A thread of the project, worker included, may `fleet ask` the agents it lists, and only those: the ask comes from `thread:<id>`, its stack starts with the thread, and the thread waits on one open ask to an agent at a time and sends at most 6 an hour. The thread reads the answer with `--wait`, `fleet ask-result` or `fleet context` ([ADR 0030](adr/0030-a-thread-asks-the-agents-its-project-lists.md)). |
| `linear` | `{ team: <KEY>, mode: shadow }` or `mode: live`: the Linear team whose tickets this project takes. Every live start requires an owner approval bound to its ticket and routing context. The legacy `ask: true` is accepted but optional; `ask: false` is rejected. One project per team. See [Linear intake](linear.md). |
| `setup` | Optional shell command, run as `sh -c` in the worktree of each repo thread (not a discussion or a folder thread) right after its handoff is delivered: install dependencies, git hooks, copy a `.env`. It runs as a job of the thread, so its end wakes the thread with its exit code and log tail ([Threads](threads.md#project-setup)). Its environment is the daemon's with a pane's additions, plus `FLEET_THREAD` and `FLEET_REPO` (the project repo the worktree comes from). Not empty. |
| `worktree` | Optional. At most 32 `sleepCaches` and 32 `envFiles`. `sleepCaches` lists regenerable paths, such as `node_modules`, `packages/*/node_modules` or `target`, and requires `setup`. Each segment may have one `*`, and the last segment cannot be a bare `*`. `envFiles` lists root names such as `.env` and `.env.local` to copy from the local repository checkout. On macOS, `yarnClassicCache` accepts the absolute directory reported by `yarn cache dir` for Yarn 1. It requires `setup`. See [Worktree files](threads.md#worktree-files). |
| `queue` | Optional [queue](threads.md#queue-thread-starts) name. A `fleet thread start` of the project with no `--queue`, `--pr` or `--prRepo` is queued there, as with `--queue <name>`; `--queue` names another queue, and a start on a PR still starts at once. Such a start is a queued start in full: it replies `{ queued, queue, ahead }`, the coordinator's 8 open workers are checked when it starts, it counts toward the 100 queued starts, and nothing starts the project's threads directly. A stalled queue frees with `fleet queue max`, `fleet queue hold <name> off` when sleeping threads hold it, by resolving a thread holding a slot, or by removing the key. Only `fleet thread start` (the `thread-start` method) reads it: starts the daemon makes on its own do not. |
| `slug` | Optional. When given, it must match the file name. |

`fleet project add` writes such a file for you, as shown below.

## Harness homes

The daemon uses `~/.claude`, `~/.codex` and `~/.pi/agent` by default. If your shell exports `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `PI_CODING_AGENT_DIR`, set the same folder in `[homes]`, since launchd does not:

```toml
[homes]
claude = "/Volumes/External/agent-homes/claude"
codex = "/Volumes/External/agent-homes/codex"
```

> [!WARNING]
> A home set there is the whole home of that harness for every session the daemon starts, its login, its settings and its transcripts. Point it at a home the harness is already logged into, or starts can block on authentication or fail.

At load, the daemon refuses a configuration whose Claude home lacks a skill its own tasks run: `plan-loop`, `plan-implement` and `implement` for live Linear workers, `pr-council-review` for a Slack-requested review. It looks for `<home>/skills/<skill>/SKILL.md`, or a legacy command `<home>/commands/<skill>.md`, and names the skill path in the error. Skills that come from a plugin are not checked. Fleet names skills neutrally and writes each one in the syntax of the harness that runs it: `/name` for Claude, `/skill:name` for Pi (which also reads `~/.agents/skills`), `$name` for Codex.

The daemon reads context sizes from the transcripts in that home. [Operations](operations.md#context-size) shows how, and how to check it.

## Modes

A mode switches the daemon's launch defaults at once, for example from a company account to a personal one; open sessions follow at their next wake or rotation. Each `[modes.<name>]` table overrides `[homes]` key by key and replaces whole `[profiles]` entries, fallback list included; agents, projects and threads then resolve as usual. A mode can only override a profile `[profiles]` declares. An empty mode is the base config.

```toml
[modes.entreprise]

[modes.perso]
homes.claude = "/opt/me/.claude-perso"

[modes.perso.profiles.chief]
kind = "pi"
model = "zai/glm-5.4"
effort = "medium"
```

The Claude account follows `homes.claude`: log in once in each home (`CLAUDE_CONFIG_DIR=<home> claude`, then `/login`). Fleet holds no credential. Share `projects/` across the Claude homes (one folder, symlinked into each): a session that has not moved yet keeps writing its transcript under its old home, and the restarted daemon reads transcripts under the new one.

`fleet mode <name>` (or `m` then `y` in `fleet control`) writes the name to `<data dir>/mode` and restarts the daemon under it; new sessions start under it once the daemon has restarted. Without the launchd agent nothing restarts: the name waits (`pending`) until you restart the daemon yourself. No file means the base config. Every session row records its mode and its launch as the daemon resolved it at start, so editing a mode after a session started does not hide its move. A session whose launch differs under the new mode (its harness, model, effort, args, or its harness's home; for an exchange, its `paneProfile` when set) moves: a thread at its next wake, when its pane is idle or done, gets a fresh session carrying its handoff note ([Threads](threads.md#a-mode-switch)); an exchange relaunches at its next idle rotation with its tail ([Interlocutor](interlocutor.md#rotation)). Until then a session keeps its old account and model: a working exchange stays on the company account until it rotates. Editing a mode without switching applies to new sessions only, like a profile edit.

A config change is checked under the base config and every mode. If the named mode cannot load at boot (removed, or a home folder missing), the daemon starts on the base config with launches held: `fleet status` and `fleet mode` show `modeError`, `resume` is refused, and `fleet mode <name>` with a valid mode clears it. Threads keep their profile, model and effort while held. The watchdog judges each thread under the mode, homes and chief-of-staff harness of the daemon that answered its snapshot, so a mode staged for the next start (no launchd agent), or a home or profile edited without a restart, does not apply to it yet.

## Owner idle on a remote Mac

The brief needs to know when you come back. It reads `HIDIdleTime` from `/usr/sbin/ioreg -c IOHIDSystem -d 4` on the daemon's Mac. If you drive that Mac from a laptop (`herdr --remote`), the daemon sees none of your input. List in `[host] idle` the commands whose output gives `HIDIdleTime`:

```toml
[host]
idle = [
  ["/usr/sbin/ioreg", "-c", "IOHIDSystem", "-d", "4"],
  ["/usr/bin/ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=3", "laptop", "/usr/sbin/ioreg -c IOHIDSystem -d 4"],
]
```

- 1 to 8 commands, each an absolute executable and its arguments.
- They all run at each sample, each cut after 5 s. The smallest idle time wins.
- A failing source next to one that reads is logged once: `host idle: host.idle.<i> unreadable: <error>`.
- The ssh key must work without a prompt from launchd, which gives no agent socket. Use a dedicated key (`-i` or `IdentityFile`), and put the laptop in `known_hosts` first.
- While the laptop sleeps or is unreachable, the brief sees no return. A 4-hour outage during remote work counts as one absence.

## Automations

`automations/<name>.md` holds one rule: on an owner event (`feedback`, `red`, `conflict`, `thread`, `ticket`), run the action of its Slack button (`start` or `retry`), in `shadow` until you set `mode: live`. See [Automations](automations.md).

## Change the configuration

Use the daemon's commands rather than hand edits. Each write checks the whole configuration. Compatible project changes take effect in the running daemon. Changes to agents, service settings or the configured working directory of an agent still trigger a restart. An equivalent configuration leaves the current run in place.

| Command | What it does |
| --- | --- |
| `fleet config show <file>` | Prints `{ file, content }`, `content` being `null` for a missing file. |
| `fleet config put <file> --from <path>` | Replaces or adds the whole file. |
| `fleet config remove <file>` | Removes a project, agent or automation file. `fleet.toml` stays. |
| `fleet project add <slug> …` | Writes a new project file. |
| `fleet restart` | Applies a hand edit. |

`<file>` is `fleet.toml`, `agents/<name>.md`, `projects/<slug>.md` or `automations/<name>.md`, with a name in `[a-z][a-z0-9-]*`, up to 64 characters. Only you and the interlocutor's exchange pane change an automation file: a one-shot of the interlocutor and a coordinator are refused.

### Edit a registered Mac routine

`fleet schedule edit` saves Mac calendar and description edits through the producer registered in the configured `[sources] routines` directory. Etabli installs its owner command at `~/.claude/scripts/routine/routine.sh`. The improvement installer provides `~/.local/bin/fleet-improvement`. Update the owning installation if Fleet reports an unsupported version. See [Scheduled tasks](board.md#scheduled-tasks) for the owner flow.

### Edit a Fleet schedule

Edit a schedule with `fleet schedule edit <id> --revision=<sha256> --changes=<json>` ([CLI](cli.md#fleet-schedule-list-fleet-schedule-show-and-fleet-schedule-edit)); read the revision with `fleet schedule show <id>`. Agent fields are cron, catch-up and an optional description specific to that trigger. The recap uses the weekday times in `slack.recap_at`. A write validates the whole configuration and replaces the source file atomically, then restarts the daemon. Restart can interrupt running one-shots.

If the file changed while you were editing, the revision no longer matches: read `fleet schedule show <id>` again, compare its saved fields with your draft, keep the other change where it overlaps yours, then send the reconciled change with the new revision. A saved change can appear on disk while the daemon still runs its earlier configuration; `fleet schedule show <id>` tells what is saved and what runs. If Fleet reports that restart needs launchd, restart the daemon and run it again.

Before downgrading to a Fleet version that predates trigger descriptions, clear each trigger description with the newer daemon and save. The CLI equivalent sends `{"description":null}`. Each write validates the complete configuration. Reopen each edited schedule and verify that the description key is absent in `fleet config show agents/<name>.md` before switching binaries. For an unsupported YAML layout, remove the key using the whole-file configuration editor and its validation.

### config put and config remove

`put` reads the new file from `--from` (1 byte to 128 KiB, no NUL). Both commands load the configuration with that one change and run the startup checks on it. They also refuse:

- an unchanged file;
- a file or folder that is a symbolic link (change it where it points), or a path that is not a file;
- the removal of a project with a live or kept thread, or an open proposal other than a `fleet.config` one;
- the removal of an agent with an open session, tick, ask or proposal.

An agent or project that names the removed file fails the checks. A removed agent's history and memory stay in the database. The write is atomic: a hidden temporary file is renamed over the target, which keeps its mode.

### project add

```
fleet project add <slug> --goal <text> --harness <claude|codex|pi>
  (--instructions <text> | --instructions-file <path>)
  [--repo <path>]... [--dir <path>] [--model <model>] [--harness-arg=<arg>]...
```

- `slug`: `[a-z][a-z0-9-]*`, 30 characters at most.
- `--goal`: one line, up to 200 characters.
- `--dir`: defaults to `<data dir>/projects/<slug>`.
- `--repo`: up to 32, none repeated.
- `--model`: up to 100 characters.
- `--harness-arg=<arg>`: up to 64 arguments of up to 500 characters, kept in order. Write them with `=`, so an argument can start with `-`.
- Instructions: up to 128 KiB. Goal and instructions are trimmed.

It refuses an existing file, a harness whose binary `fleet.toml` does not set, and a project that would not read back exactly as given. It never replaces a file and never leaves a partial one. It prints `{ project, file, restart }`, where `restart` is `reloaded`, `unchanged`, `restarting` or the reason the change could not take effect.

### restart

`fleet restart` runs the checks of a start first. A broken configuration is refused with its errors, and the running daemon keeps going. Otherwise it answers `{ "restarting": true }`, exits, and launchd starts it again (after a delay when it ran under 10 s). Pane sessions survive. Running one-shot sessions are terminated mid-turn (`daemon-stopped`) and must be launched again after restart.

It works only under the launchd agent. Anywhere else it refuses: `restart needs the launchd agent com.tonours.fleet; restart the daemon yourself`.

### From the interlocutor

The interlocutor (the exchange or a one-shot) and a coordinator thread run `fleet project add`, `fleet config put` and `fleet config remove` as proposals, also while paused. Such a session acts as you, so its proposal is approved at creation (`decided_via` is `proposer`): the change is written and the daemon reloads it when compatible. From your shell the commands write directly. Each proposal carries:

- **`fleet.project`**: the arguments are the whole project. The summary shows the harness, model, repo count, args and dir, so you see which permissions it gives before approving.
- **`fleet.config`**: the arguments are the file, the whole new content (`null` for a removal), the SHA-256 of the file it replaces and a diff. The summary reads `add|replace|remove <file> · -<n> +<m> lines`.

The interlocutor may change or remove a project file, and add or remove an agent file. Its exchange pane also replaces an ordinary agent file (neither before nor after the change a specialist's definition) and writes `automations/` files at once, as you would, and the daemon logs each such write (`config: <file> written by chief-of-staff (<session>): sha256 <before>..<after>`); a one-shot of the chief never does. A specialist's definition, its own agent file and `fleet.toml` stay yours, since they carry permissions (`allow`).

A change to a specialist's agent file (its agent is a specialist, or the file declares `specialist:` before or after the change) is a specialist's definition. Its `fleet.config` proposal carries `"owner": true`, is never approved at creation and skips the decider: it waits for you, and anyone else's `fleet approve` or `fleet reject` is refused (`approve refused: only the owner decides a specialist's definition`). A plain proposal whose file became a specialist's definition before you approve it is refused: `<file> is a specialist's definition now; propose it again`.

A coordinator thread's pane (a top-level thread, `working` or `blocked`) gets the same, with the thread as origin. Its workers are refused ([Threads](threads.md#worker-threads)).

An approval checks everything again, writes, ends the proposal `done` and applies the same reload rules. A rejection writes nothing, and `fleet settle` refuses these proposals. A `fleet.config` approval also refuses when the file changed since the proposal. A refused approval leaves the proposal pending. Proposing the same change twice returns the pending proposal.

## Optional source routing and supervision

The source router, the watchdog and the Acting Ahead executor are off by
default. This explicit configuration keeps those defaults:

```toml
[superagent]
version = 1
router = false

[superagent.watchdog]
enabled = false
recover = false
restart_daemon = false

[superagent.ahead]
enabled = false
publish = false
daily_limit = 1
```

GitHub and Linear source policies are Off when omitted. For each active source,
set an explicit `allow` scope and choose `off`, `observe` or `auto`. Observe
records receipts without router evaluation or shadow test commands. Auto can
supply context to subscribers; `router = true` also evaluates unmatched events
for delivery to existing active threads. Existing explicit Slack owner commands
keep their routing.

Router evaluation, watchdog evaluation and Acting Ahead require a Claude
`chief-of-staff`, or a Pi one with an `allow` list. Acting Ahead also requires `[binaries] gh`, macOS
`sandbox-exec` and a rule whose path is an existing configured project repo.
Its source policy and rule must both be Auto to execute. Publication still
requires `publish = true` and an explicit owner command with the confirmed SHA.

Reload configuration through the [checked change workflow](#change-the-configuration).
Setting `enabled = true` does not start anything by itself: run `fleet-service
setup` (or the next `activate`), which installs the watchdog's launchd job beside
the daemon's, and removes it again once `enabled` is false. Recovery and daemon
restart remain separate opt-ins. Use the [source routing guide](superagent.md) for complete policy,
watchdog and Acting Ahead examples.
