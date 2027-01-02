# The factory

The factory takes one request and carries it to a PR you only have to merge. Fleet moves it, [Etabli](https://github.com/Tonours/etabli) says what each change owes, and GitHub runs the checks. One request is one order, and one order is one PR.

| Step | Who | What it takes |
| --- | --- | --- |
| **Plan** | the agent | A plan that is `READY` in Etabli's format. You are not asked to approve it |
| **Code** | the agent | A draft PR, what it ran, and how the change answers the plan |
| **Checks** | GitHub | The checks that the base branch requires, on the last commit. [When it requires none](#when-the-base-requires-no-check), every one that reported |
| **Review** | another model family | One Logic review and, when the change needs it, one Threat review. Only what they grade `high` sends the change back. Two rounds at most, then you decide |
| **Merge** | you | On GitHub. Fleet never merges the PR of an order. It names the checks that failed without being required and counts the remarks of the reviews, and you decide |

No model decides where an order stands. The daemon reads the plan, the PR, the checks and the reports itself, and keeps every step ([ADR 0055](adr/0055-an-order-carries-one-change-to-its-merge-on-recorded-evidence.md)).

## Open it to a project

1. Install Etabli's workflow in the Claude home, as `workflow/`. Orders read `workflow/runtime/factory-recipe.json` there, and reviews run `scripts/run-reviewer` beside it.
2. Log in at least two of the reviewers of Etabli's pool, such as Claude Code and Codex. The one that reviews is never of a family that wrote the change.
3. On GitHub, have a rule on the default branch require its checks, when you may add one. [Without it](#when-the-base-requires-no-check) an order proves less. To follow the rule Fleet needs write access alone: GitHub gives the names of these checks to anyone who may write to the repository.
4. Add `orders: true` to the project's file ([Configuration](configuration.md#projects)), then restart the daemon.
5. On the first order, look at the agent's pane: Claude Code asks once whether you trust the repository, and the agent starts after your answer.

`fleet order workflow <project>` then shows the line its orders will follow.

## Follow an order

Start one with [`fleet order start`](cli.md#fleet-order-start-fleet-order-show-and-fleet-order-abandon), or with **Nouveau travail** in [Fleet Desktop](desktop.md#orders). Write the request as you would write a ticket: what must be true once it is done, and what must not change. You can also say each in one sentence of its own: at the merge, both come back with what the review saw of them ([ADR 0065](adr/0065-an-order-shows-its-owner-what-they-expected.md)).

Some files and folders are out of reach of an order, such as `.github`, even when the request allows the change: have it made outside an order. **Nouveau travail** lists them, and both ways to start say when your request names one. Neither holds the start back.

Etabli's recipe opens `.claude` to orders, with all that it holds. Each version of such a change gets a Threat review ([ADR 0070](adr/0070-an-order-may-change-claude-for-a-threat-review.md)). To close it for a project, reserve it in the [line of that project](cli.md#fleet-order-workflow-project).

A Linear ticket that you approve can start as an order too, from Linear or from `@fleet fix` in Slack: turn it on for a team in [Linear intake](linear.md#tickets-for-the-factory).

Then leave it. Fleet wakes the agent when something is its to give, asks the reviewers, brings the base in, takes the PR out of draft and tells you. It calls you before that in two cases only: the agent has a question that is yours, or the order is held, with the reason. The reviewers read what you answer to such a question, and nothing of what you write in the conversation of the agent ([ADR 0073](adr/0073-a-reviewer-reads-what-the-owner-answered.md)).

The agent is told when another live thread or an open PR of the repository [changes the same files](cli.md#fleet-order-plan), and you see the same list on the order. It holds nothing back: the agent reads the other change, and asks you when both solve the same problem ([ADR 0077](adr/0077-an-order-names-the-work-that-crosses-it.md)).

Read the remarks of the reviews before you merge: the notice that the PR is ready says how many there are. A defect graded `medium` holds nothing back, and no agent is asked to fix it ([ADR 0072](adr/0072-a-review-blocks-by-what-it-found.md)).

Put one aside with **Suspendre…**, or [`fleet order suspend`](cli.md#fleet-order-suspend-and-fleet-order-resume): Fleet starts nothing more for it until you take it up again. A turn or a review that already runs goes to its end, and its tokens count.

## When the base requires no check

Adding the rule takes an administrator. Without it, every check and status that reported on the last commit of the PR counts instead ([ADR 0067](adr/0067-without-a-required-check-every-check-that-reported-counts.md)).

- They passed when all are over, none failed and one at least passed. A skipped one counts for nothing.
- GitHub never says how many checks will come. So Fleet waits while a workflow runs, then until nothing changed for a minute, and three minutes at least. A check that comes later still counts, until the merge.
- The order says from its start that this proves less: a check that the PR removes or turns off would not be missed. When the PR changes files of the CI, the order names them. Read them before you merge.
- When no check came after ten minutes, the order is held.

## What an order costs

Fleet counts the tokens of an order that no cache gave, in the whole and in each step: those of its agent, from its transcripts, and those of its reviewers, from their reports ([ADR 0063](adr/0063-an-order-counts-the-tokens-it-used.md)). The [sheet of the order](desktop.md#the-sheet-of-an-order) shows them, and `cost` in `fleet order show <id>`. The count of an open order is renewed every five minutes. Once the order closes, it stays on record.

- A correction counts in the step where the order is, as its time does: what a review sends back is in the review.
- `whole: false` marks a least: a transcript is gone, or a reviewer did not say what it used or still runs.
- An order that closes during a review is counted once that review reports, or after its deadline.
- They are tokens, not money: a subscription has no price for each one.

## What holds an order

| Reason | What to do |
| --- | --- |
| Its agent asks for a reserved path, such as `.github` | Abandon the order: its agent, branch and PR stay, and it carries the change as an ordinary PR. Or do that part yourself |
| No check ran, and the base branch requires none | Take the PR out of draft if its CI skips drafts, start a workflow on its branch, or add one to the base branch and merge that branch into the PR. The order then goes on by itself |
| Two reviewers failed | Mend why, such as an expired login, then `fleet order retry` |
| The second round of a review blocks, and only the agent answered it | Read the objection and the answer, which nobody checked. `fleet order retry` has the change checked once more, or merge the PR on GitHub as it is ([ADR 0068](adr/0068-an-objection-that-only-its-author-answered-waits-for-the-owner.md)) |
| Three wakes brought nothing | Look at the thread, then `fleet order retry` |
| Fleet's own command does not run, so its agent can run nothing | Put back the file that the reason names, which a security tool may have removed. The order then goes on by itself |
| The PR was closed | Reopen it, or abandon the order |
| Several open PRs come from its folder | Fleet counts the PRs of every branch that the folder was ever on, and names them. Close all but the one that carries the order, without merging them: such a merge would end the order. Their work can go out again from a branch that the folder was never on |

## Ask for more, and learn

A project can ask for more than the recipe, never for less: its own steps, reserved paths, a Threat review every time ([line of a project](cli.md#fleet-order-workflow-project), [ADR 0056](adr/0056-a-project-may-only-strengthen-its-line.md)).

When the same trouble comes back in the last orders, Fleet proposes one addition for it. You add it or set it aside, then see in how many orders the trouble came before and after ([ADR 0057](adr/0057-a-line-learns-only-by-its-owner.md)).

Once ten closed orders have new evidence, a model reads what their agents did and proposes up to three improvements to the code, Fleet or Etabli's rules. A new owner observation makes an earlier order eligible again. Each proposal shows its cause and quotes. You start it or set it aside, and you merge its PR ([ADR 0058](adr/0058-a-model-reads-the-traces-of-orders-and-its-owner-picks.md)). `fleet order study --run` asks for one now.

## Check whether an improvement helped

1. **Record what happened.** Open a closed order from **Travaux finis** or its [project page](desktop.md#the-page-of-a-project), and choose **Noter le résultat**. If a later PR corrects or reverts the change, give its number, the cause and, for an abandonment, any order that took over. A later PR or another order with the same request is a lead. Confirm the link yourself. An unevaluated delivery stays unknown.
2. **Check the proposal.** Open the project from **Aujourd’hui** or search, and find **Analyse des traces**. Read the quotes alongside the trace coverage, the proposed remedy and the measure it should change. A quote can be accurate while the explanation is wrong. If you have a repeatable failure, ask for a test or a check in the brief. If you set a proposal aside, say why. Future studies see the decision in context.
3. **Try the idea.** Optionally [compare variants on a synthetic task](cli.md#test-a-proposal). Inspect the failures and the independent control. This can suggest a variant to try. Keep a test of the actual failure in the affected repository. Edit the brief and start it when you are ready.
4. **Distinguish merge from use.** A new rule may take effect days after its PR merges. Once you know it is in use, choose **Confirmer la mise en service**. If the agent stopped while its PR was open, Fleet can check the original PR on GitHub when you confirm. Only a verified merge can proceed. This records a date. It deploys nothing.
5. **Come back to the result.** Compare later orders and cite the ones that support your conclusion. Look for more rework or weakened tests, even when the change saves tokens. If the evidence is thin, record an inconclusive finding. You can revise a finding. If it shows harm, decide whether to undo the change in its repository. Fleet never reverts it on its own.

The [owner terminal](cli.md#record-an-observation) can do the same work. A new
assessment keeps the previous one and leaves the order journal intact
([ADR 0076](adr/0076-the-owner-judges-an-improvement-after-activation.md)).

### Read the numbers

The overview covers the last 40 closed orders, in the order Fleet recorded
their closures. A clock change or late cost report leaves that sequence
intact. Each comparison uses only the projects and checkouts that supplied
the quotes. Fleet records the checkout when an order starts. Two paths to
that checkout count together, even if a symlink later changes destination.
Orders from before schema 109 and newer orders whose checkout Fleet could
not identify at admission stay in the journal. Fleet excludes them from
comparisons, verdict evidence, follow-up PR suggestions and restart links.
They cannot bring local decisions into another study on the strength of a
matching path alone.

For migrated improvements, the owner's checkout confirmation also sets
the scope for later observations. Those orders still need a recorded
checkout at admission. Earlier orders without one remain outside the
comparison.

Fleet links new sessions to the order when the pane starts. A clock rollback
cannot hide a matching pane or give it the traces of a previous thread.
On upgrade, Fleet uses the session that asked a question to distinguish
successive uses of a thread ID. It uses question time for sessionless
questions only when the thread has a single admission. Once upgraded,
Fleet links new questions at creation, even
if the clock moves back. When a question names a session, Fleet counts
the answer only if that session belongs to the open order. A delayed
question from an earlier session cannot inflate a replacement's count.

Among orders that Fleet has never studied, the earliest admission sets the cutoff.
Reference orders must have closed before that admission.
Fleet uses the order of admissions and closing events, even when the clock
moves back. Later cost readings do not count. If every order was studied
before, Fleet uses the last admission and event recorded when the study began.
A late correction therefore cannot move the cutoff back to an old incident.
Later orders must start after activation and be closed. Fleet records the
last order admitted at activation. The comparison and the owner's citations
use that same boundary even when timestamps tie or the clock moves back.
Both sides exclude the whole study batch and the order implementing the change.
Fleet looks at up to 40 candidates
per side, stopping at ten that can answer the chosen question. The figures
can change when further evidence arrives. The study prompts you to review
the result at ten eligible orders, when the search reaches its limit, or
after 30 days. You can decide earlier or leave it in observation. Only you
can record a verdict.

Each indicator has its own denominator. Repeated reads and tool calls require
complete counters, even if the text of the study was shortened. An order
without a Logic review says nothing about what that review
would have found. A failure counts at most once per order. The 95% Wilson
interval gives a sense of sample uncertainty. Similar orders can share a cause,
and the workload, model and rules can all change together. Fleet flags differences
in the rules, recipe, requested model and effort recorded at admission. Each
sample counts missing settings separately. Read the orders
before drawing a conclusion. A token total includes complete counts only.
Partial and missing counts appear separately.

For owner attention, Fleet links each question to the open order when the
agent asks it. If the thread is pruned before the order closes, Fleet keeps
the number of questions the owner answered. If the thread was already gone
at upgrade, the count is unknown.

Under **Appris** on the project page, **Suivi des règles** shows which rules the orders actually
carried. The first and last dates come from observed use. They cannot date
an installation. A finding can name a file without telling us how often
it was reviewed. Fleet shows those recurrences without a rate. On a full
line you can inspect or dismiss an addition while keeping your draft.
If trouble keeps returning, consider a check. If a rule looks obsolete,
review its removal in the usual workflow diff. All edits still go through
the owner and the base recipe still applies.

## What it does not do

- It takes one kind of change, at Etabli's `standard` tier. A change that needs a higher one stops.
- It deploys nothing. An order ends when its PR is merged, and its [sheet](desktop.md#the-sheet-of-an-order) then says **Fusionné**.
- It deletes no order. Operations says [what is kept](operations.md#what-is-kept-of-an-order) and [what model providers receive](operations.md#what-an-order-sends-to-model-providers).
- Steps marked `declared` are the agent's word, which never lifts what a review blocks on. A demand that a machine can check belongs in the CI of the project.
- The first orders are a trial. The overview checks the first thirteen admissions and counts only orders that reached a plan. Two owner-attributed plan failures reopen the decision to build without approval. Where missing causes could change that result, the count is undecided. You still decide what to do ([ADR 0066](adr/0066-two-failed-plans-reopen-the-choice-to-build-without-approval.md)).
