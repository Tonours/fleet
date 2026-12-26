# Troubleshooting

Diagnose before you change anything. Each step reads. The fixes that write belong to the owner's terminal, and only when the owner asked for them.

## The daemon does not answer

`fleet: cannot reach the fleet daemon at <socket>: <reason>` (exit 1). The owner can check `fleet logs daemon --no-follow`, which reads the daemon's log file without the daemon. The socket is `~/Library/Application Support/fleet/fleet.sock`, `~/.local/share/fleet/fleet.sock` on Linux (`FLEET_DATA_DIR`, `FLEET_SOCKET`).

1. `launchctl print gui/$(id -u)/com.tonours.fleet`, or `systemctl --user status com.tonours.fleet` on Linux: is the service loaded, its state, its last exit code.
2. `tail -n 50 ~/Library/Logs/fleet/daemon.log`, or `~/.local/state/fleet/daemon.log` on Linux: the daemon's own reason (a configuration that does not load, a crash).
3. `~/Library/LaunchAgents/com.tonours.fleet.plist`, or `~/.config/systemd/user/com.tonours.fleet.service` on Linux, names the daemon it runs; a path that no longer exists means the install moved.
4. On Linux setup refuses without a systemd user session, and the daemon does not start on a kernel older than 6.5. `secret-tool` (Linear key, Slack tokens), `notify-send` (alerts) and `/usr/bin/bwrap` (Acting Ahead) are separate packages, named in `docs/install.md`: a missing one stops only its own feature.
5. Fix (owner): the herdr action `fleet: setup` (`herdr plugin action invoke fleet-setup --plugin fleet`), or `bin/fleet-service setup` without the plugin, installs or refreshes the agent; `fleet restart` once the daemon answers again.

## A command is refused

Exit 1 with the reason on stderr, then the next step after a `;` when there is one. The table quotes the reason only. The refusal is the rule. Never retry it from another shell, without `FLEET_SESSION_ID`, under `nohup` or any other way around.

| Message | Meaning |
| --- | --- |
| `owner action refused: caller descends from fleet session <id>; run it from a terminal outside fleet panes` | An owner command from a session that is not the interlocutor's or an open coordinator's: a worker, another agent, an ended or replaced session. Workers are always refused. Ask with `fleet question` or in your answer. |
| `owner action refused: cannot verify the caller` | The daemon could not classify the process, or fleet gives it no authority on purpose (a review observer, a `fleet run` job). An agent stops there and says so in its answer; the owner reads the reason in the daemon log. On Linux the message ends with `(caller environment ...)` when the environment of the process or of one above it names an open session or a running job, or cannot be read (under `sudo`). |
| `thread start refused: only the owner or chief-of-staff starts a thread` | Only the owner, the interlocutor's exchange pane, a specialist, a coordinator thread for its own workers, or the chief's one-shot for the owner's own Slack message or Desktop chat turn. Its other one-shots are refused. In Slack the owner can also type `start <project> <task>`. |
| `thread start refused: only the owner or chief-of-staff starts a thread with --plan` | `--plan` is for the owner and the interlocutor, not a thread. |
| `question refused: --plan is for a thread started with --plan` | `fleet question --plan` only from the live session of a thread started with `--plan`. |
| `answer-question refused: question <id> is a plan review; only the owner answers it` | The interlocutor and coordinators cannot answer a plan gate. The owner answers from the CLI or Slack. |
| `thread start refused: thread <id> …`, `a thread starts no discussion` | Worker limits: no discussion, not from a worker (`was started by thread <id> and starts no thread`), the coordinator `working` or `blocked` (`thread <id> is <state>`), at most 8 open workers (`already has 8 open threads; add --queue <name> to start it when one ends`: queue it with `--queue <name>` and fleet starts it once a worker ends). A worker may sit in any project. |
| A queued start that never starts | `fleet queue` names the threads holding the queue's slots. A `starting`, `working` or `blocked` thread holds one, and a `sleeping` one in a held queue (`fleet queue hold <name> off` frees it): resolve a `working` or `blocked` one, answer or close the pane of a `starting` one (`thread resolve` refuses it; a closed pane fails it at the next sweep), or raise the cap with `fleet queue max <name> <n>`. Nothing starts while the fleet is paused. An item `cancelled` or `failed` carries its reason. |
| `--pr <number> needs a PR URL in a project with several repos`, `cannot check out PR #<n>: <git error>` | `--discussion --pr` with a bare number needs a project with one repo: pass the PR URL. A failed clone or fetch of the PR's head fails the discussion and leaves no `repo/`. |
| `thread handover refused: …` | `does not hand itself over` or `coordinates only its own workers`: a coordinator hands over only its own workers. `thread <id> already has a handover waiting (<id>)`: cancel it with `fleet thread handover <thread> --cancel` or wait for it. A busy thread (pane not idle, draft in its input box, background work, a question, an answer not yet typed, another call holding it for more than 30 s) does not refuse: the handover is recorded as `{ deferred, waitsOn }` and applied once the thread is free, or expires after 30 minutes. |
| `ask thread refused: only chief-of-staff, the thread's specialist or its coordinator asks a thread; …` | The text names the route: a thread asks its coordinator or the owner with `fleet question` and reads other threads in `fleet context`. `fleet ask thread` takes the interlocutor's exchange pane, the chief's one-shot for the owner's own Slack message or Desktop chat turn, a specialist for the threads it started and the code threads on its repos, or a coordinator's pane for its own workers. |
| `thread steer refused: only the owner, chief-of-staff, the specialist that started the thread or its coordinator steers it` | Steer only a thread you started (a specialist) or one of your own workers (a coordinator); for any other thread give a direction with `fleet ask thread` (`--wait` holds the call for its answer). A worker is refused earlier: `owner action refused`. |
| `withdraw-question refused: …` | Only the thread's own live session, on its own open question; never a breaker question. `question <id> is answered` or `is withdrawn`: follow what fleet typed, or drop the question. |
| `session <id> runs no fleet agent`, `session <id> is thread <thread>'s and runs no fleet agent` (``; a thread asks with `fleet question` `` after `fleet ask`) | Thread and discussion sessions cannot `fleet propose`. A thread runs `fleet ask` only from its open session while working or blocked. |
| ``thread <id> may not ask <agent>: project <p> does not list it in canAsk; use `fleet question` `` | A thread asks only the agents its project's `canAsk` lists. Add the agent there, or ask the owner or coordinator with `fleet question`. |
| `thread <id> already waits on ask <ask>`, `thread <id> already asked 6 times this hour` | A thread waits on one open ask to an agent at a time and sends at most 6 an hour. Read the open one with `fleet ask-result <ask>`; the same request again returns it. |
| `<command> takes 0 arguments: pass the text with --text <text> or --text-file <path>` | A usage error, exit 2 with the usage of that command: `fleet question` and `fleet remember` take their text by flag, not as an argument. |
| `session <id> is no longer the session of thread <thread>` | `fleet remember` from an ended or replaced session of the thread. |
| `ask cycle: <agent> is already in the stack …` | The ask would loop back through the chain; answer from what you know. |
| `unknown agent <name>`, `unknown thread <id>` | Not in the configuration, or not a live thread: `fleet context`, if you may run it, lists both. |
| `fleet is paused`, `the fleet is paused` | The kill switch is on. `fleet resume` lifts it: the owner's call, never yours to make unasked. |
| `thread done refused: …`, `write the report to <path> first` | Only the thread's own open session. A discussion ends once its report is written, without `--evidence`. Any other thread claims it is done with `--evidence <text>`, while `working` or `blocked` and with no open PR: an open PR ends its thread. |
| `answer-worker refused: …` | Only a coordinator's own session answers, and only a question one of its workers asked (`question <id> is not a worker's question for its coordinator` otherwise, `session <id> is not the coordinator of thread <worker>` for another coordinator). A worker's question goes to the decider once its coordinator is resolved or failed. |
| `answer-question refused: question <id> is thread <thread>'s own; the owner or the interlocutor answers it` | A thread never answers its own question, open or not. Leave an open one to whom it was asked. |
| `question <id> is not open`, `question <id> has no options to recommend`, `recommend must be one of the options of question <id>: …` | `fleet escalate` only takes an open question, and `--recommend` only an option key of it. |
| `fleet: do not poll CI or the PR; end your turn: …` | `fleet hook` (or, on Pi, the `fleet-guard` extension asking it) denied a `gh pr checks --watch`, a `gh run watch`, a `sleep` or `until` loop around `gh pr checks`, `gh pr view` or `gh pr status`, a Monitor on them or a CronCreate naming a PR or CI. End your turn, fleet wakes you on failed checks, on green checks of a draft PR and on reviews. |
| `fleet: the shell would run a part of your reply …` | `fleet hook` (or `fleet-guard` on Pi) denied the answer to a private message: a line of it is the closing word of the heredoc, another command follows, or that word has no quotes and the answer holds a `$`, a backtick or a line that ends with `\`. Put the word in quotes, rephrase that line and run the command alone. |
| `fleet: the shell could run a part of a reply given this way …` | The same hook does not know how the shell reads that command: an `echo` piped to `fleet inbox`, a here-string, two heredocs, a command inside another one. Run the command that came with the message as it stands and alone, or write the answer to a file with your file tool and give its path to `--file`. |
| `fleet: <tool> is not in this agent's allow list` | On Pi, fleet-guard asked `fleet hook`, and the agent's `allow` list does not admit that tool, or that Bash command is not one plain command matching an entry (no `;`, `&&`, `|`, redirection, `$` or backtick). Run one listed command at a time; the owner adds an entry to `allow` in the agent file. |
| `fleet: Write on <path> is outside this agent's allow list` (or `Edit`) | On Pi, the write is not inside an `Edit(//<folder>/**)` folder of `allow`: use an absolute path strictly inside it, with no `.`, `..`, symlink or non-ASCII space on the way. |
| `<command> refused: only the owner, chief-of-staff, a specialist or a coordinator thread …` | The caller is none of them. |
| `--shows does not match <item>, which shows: <line>` | `--shows` was given and is not the item's line: copy it from `fleet context`, or leave it out. |
| `<item> has no one-line form` | Its `shows` is `null`: the owner decides it from the CLI, after `fleet context`, or in `fleet control`. |
| `thread start refused: <project>/<slug> is already a live thread (<id>)` | Slugs are unique among a project's live threads: give the new thread another `--slug`, or `fleet ask thread` the live one. |
| `thread handover refused: thread <id>: <work> still running in the background` | The session still runs background work. A caller that can wait gets `{ deferred, waitsOn: "background" }` instead: the sweep applies the handover once it ends, and drops it after 30 minutes; `fleet thread handover <thread> --cancel` ends it. |
| `agent <name> did not start: no status report (OSC 7501) within <n> ms` | On hc, the harness never reported its state: a Pi older than 1.5.0, or `PI_PROGRAM_STATUS=0`. The owner updates Pi; meanwhile start or hand over with `--harness claude` or `--harness codex`. |
| `agent <name> exited before it reported its status (OSC 7501); the pane shows: …` | On hc, the typed command ended before the harness reported: a wrapper on `PATH` (a geder shim, a version manager) refused or failed, or the harness crashed. The reason is the end of `the pane shows`; for a geder refusal see the geder skill. |
| `the agent does not run inside the pane shell` (at a start or a wake) | After the start, the pane's foreground program is not a tracked child of its shell: the agent exited at once, or a shell startup file `exec`s a wrapper with its own terminal (cursor-agent's shell integration does, `docs/hc.md`, Caveats). Read the pane; the owner fixes the startup file. |
| `focus needs the herdr app` | `fleet jump` on hc without `[binaries] herdr-app`. |
| `fresh refused: <agent> has no exchange` | `fleet fresh <agent>` names an agent with no exchange pane: only the interlocutor and a specialist with `exchange` have one. |
| `run refused: invalid resource <name>` | A `--resource` name is 1 to 64 characters: a letter or digit, then letters, digits, `.`, `_` or `-`. |
| `question <id> changed since you opened it; open it again` | In `fleet control`, the question changed after the owner opened it. Open it again from the You list. |
| `not sent: the snapshot is N s old; refreshing, confirm again` | A `fleet control` write from a snapshot older than 10 s. Nothing is queued: confirm again once it refreshed. |
| `this daemon predates fleet control decisions; run fleet-service update` | The CLI is newer than the daemon. The owner updates both. |

## A thread looks stuck

Read its entry in `fleet context` first.

- `state: "starting"` for minutes with `pane: "blocked"`: the harness asks something at start, often Claude Code's trust prompt for a new repository. The owner answers it in the pane (`fleet jump <session>`).
- `state: "working"` with `pane: "idle"`: its agent stopped without a question. Look at the pane before typing into it; the coordinator gets a `fleet: worker update` on its own. With the project's `idle-ladder` rule on (default), fleet nudges it after 30 min, hands it over to a fresh session 30 min later, then raises a question to the chief (chain `ladder`): at most one of each a day.
- `state: "working"` with `session: null`: its session ended; the owner resolves it or starts a new thread.
- `state: "sleeping"`: it waits on someone else (a review, a check) or, for a coordinator, on its workers. A matching event wakes it. Nothing to do.
- `state: "blocked"`: an open question from it in `questions`. Look at `coordinator` and `escalated`: a worker's question waits for its coordinator, another for the decider, and only an escalated one waits for the owner.
- `state: "failed"`: `error` says why; whatever git made stays in place.
- A question saying a breaker tripped: the same wake failed repeatedly without progress. The owner answers `continue` or `stop`; `stop` holds that cause for good.
- `state: "resolved"` with `kept` set: the worktree or branch stayed. Git or disk errors get up to 3 retries, every 10 minutes. Saved changes or commits go straight to the decider. Read `kept`, fix the cause, then `fleet thread resolve <project>/<slug>` runs cleanup again; `--discard` drops a worktree you do not want to save.

## A Linear ticket does not move

Read its entry under `tickets` in `fleet context`: `state` and `note` say where it stands. The states and the usual causes (no key in the Keychain, a folder Claude has not trusted, a thread stuck starting) are in `docs/linear.md`, Troubleshooting.

## An install or update fails

- `fleet build: no published binaries (<why>) and cargo not found; …`: `dist` does not hold this commit (`dist holds <commit>, not <commit>`: it is published by hand with `scripts/publish-dist.sh`, so it may lag `main`), the checkout has local changes, or git cannot fetch `dist`. Install Rust, then run `fleet: update` again; herdr keeps the installed version meanwhile. Installing Rust (rustup) makes the build compile from source instead.
- `fleet-service update` refused: the clone has local changes, another install runs (its lock is named), or herdr lists the fleet plugin (one machine runs one fleet: update the plugin with `fleet: update`).
- `fleet update: the plugin is linked from <root>; …`: a linked checkout updates by hand: `git pull --ff-only`, `sh plugin/fleet.sh build`, `fleet restart`.
- `left <path>: not a fleet skill link`: setup found something else at `<home>/skills/fleet` and left it; link by hand if wanted (`ln -s <checkout>/skills/fleet <home>/skills/fleet`).

## A configuration change is refused

`fleet config put` and `fleet restart` check the whole configuration first and change nothing when it does not load: the message names the file and the key. Read the file back with `fleet config show <file>`, fix it, and put it again. Unknown keys are refused, and every path must be absolute.
