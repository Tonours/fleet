//! The owner's `@fleet fix`: Fleet takes the Linear ticket (assigns it to the
//! owner and moves it to the team's Todo when needed) and records a grant that
//! answers the intake's own approval question once, like the owner's click.
//! A keyless fix has Fleet create the drafted issue, then take it the same way.
use super::*;
use crate::daemon::slack::{FixCreateOutcome, FixDraft, FixLookup, OwnerOnlyFn, TakeFix};
use crate::storage::db::{FixCreated, FixGrant, QuestionAnswer, SlackFixStart};
use crate::time::parse_ms;

pub const FIX_GRANT_TTL_MS: i64 = 2 * 3600 * 1000;
const FIX_READ: &str = "query FixRead($id: String!) { viewer { id } issue(id: $id) { id identifier title description url updatedAt priority priorityLabel state { name type } labels { nodes { name } } parent { identifier title } children(first: 50) { nodes { identifier title state { name } } pageInfo { hasNextPage } } comments(first: 50) { nodes { body createdAt user { name } } pageInfo { hasNextPage } } assignee { id } team { id key states(filter: { type: { eq: \"unstarted\" } }) { nodes { id name position } } } } }";
const FIX_TAKE: &str = "mutation FixTake($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }";
const FIX_TEAM: &str = "query FixTeam($key: String!) { teams(filter: { key: { eq: $key } }) { nodes { id key states(filter: { type: { eq: \"unstarted\" } }) { nodes { id } } } } }";
const FIX_CREATE: &str = "mutation FixCreate($input: IssueCreateInput!) { issueCreate(input: $input) { success issue { id identifier url title description team { id } } } }";
const FIX_LOOKUP: &str = "query FixLookup($id: String!) { issue(id: $id) { id identifier url } }";
const UNREADABLE: &str = "Linear cannot be read now.";
const INVALID_FIX: &str = "invalid fix request.";
pub const FIX_LATE: &str =
    "Not started: the ticket came over 2 hours after your message; send @fleet fix in the thread.";
/// Linear's returned description may grow from the draft as it normalizes the Markdown.
const RETURNED_MAX: usize = 4 * 8000;

static STRICT_TS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{1,12}\.\d{6}$").expect("valid pattern"));
static UUID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
        .expect("valid pattern")
});
static UUID_V4: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
        .expect("valid pattern")
});
const PRIORITY: &str = " · Priority: ";

#[derive(Debug, Deserialize)]
struct FixTeam {
    id: String,
    key: String,
    states: Nodes<Started>,
}

#[derive(Debug, Deserialize)]
struct FixIssue {
    id: String,
    assignee: Option<IdRef>,
    team: FixTeam,
    priority: Option<f64>,
    #[serde(flatten)]
    issue: Issue,
}

/// An issue read for a fix, with the viewer the take assigns it to.
struct FixRead {
    key: String,
    viewer: String,
    found: FixIssue,
}

/// What a fix may do once its checks pass.
struct FixPlan {
    project: ProjectSpec,
    todo: String,
    kind: String,
}

enum Updated {
    Done,
    Refused,
    Lost,
}

/// Milliseconds of a Slack ts written exactly as Slack does (`1734567890.123456`).
fn strict_slack_ms(ts: &str) -> Option<i64> {
    STRICT_TS.is_match(ts).then(|| slack_ms(ts)).flatten()
}

/// When a keyless fix sent at Slack ts `since` may no longer write to Linear.
pub fn fix_deadline(since: &str) -> Option<i64> {
    strict_slack_ms(since)?.checked_add(FIX_GRANT_TTL_MS)
}

/// The `fix` of a keyless fix's start: exactly `since` (a Slack ts) and `direct`.
pub fn fix_start(value: &Value) -> Result<SlackFixStart, String> {
    let invalid = || INVALID_FIX.to_string();
    let map = value
        .as_object()
        .filter(|map| map.len() == 2)
        .ok_or_else(invalid)?;
    let since = map
        .get("since")
        .and_then(Value::as_str)
        .filter(|since| fix_deadline(since).is_some())
        .ok_or_else(invalid)?;
    let direct = map
        .get("direct")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    Ok(SlackFixStart {
        since: since.to_string(),
        direct,
    })
}

/// Whether a take's fields are what Fleet stores: its issue id a lowercase v4 UUID, the team
/// id a UUID, the texts non-empty within limits, `since` a Slack ts.
pub fn take_fix(take: &TakeFix) -> Result<(), String> {
    let text = |value: &str, max: usize| !js_trim(value).is_empty() && value.chars().count() <= max;
    let valid = UUID_V4.is_match(&take.issue_id)
        && UUID.is_match(&take.team_id)
        && text(&take.title, RETURNED_MAX)
        && text(&take.description, RETURNED_MAX)
        && fix_deadline(&take.since).is_some();
    valid.then_some(()).ok_or_else(|| INVALID_FIX.to_string())
}

/// Milliseconds of a Slack ts (`1734567890.123456`).
fn slack_ms(ts: &str) -> Option<i64> {
    let (seconds, micros) = ts.split_once('.').unwrap_or((ts, "0"));
    let micros = format!("{micros:0<6}");
    Some(seconds.parse::<i64>().ok()? * 1000 + micros.get(..3)?.parse::<i64>().ok()?)
}

/// The snapshot's hash with the state name blanked, so Fleet's own move to Todo
/// keeps the grant while every other change (priority included) breaks it.
pub fn fix_hash(snapshot: &str) -> String {
    let lines: Vec<String> = snapshot
        .split('\n')
        .enumerate()
        .map(|(index, line)| match line.rsplit_once(PRIORITY) {
            Some((_, priority)) if index == 2 && line.starts_with("State: ") => {
                format!("State:{PRIORITY}{priority}")
            }
            _ => line.to_string(),
        })
        .collect();
    sha256_hex(&lines.join("\n"))
}

impl Linear {
    /// Takes `identifier` for the owner's `@fleet fix` sent at Slack ts `since`:
    /// the reply text, or why not.
    pub async fn fix(&self, identifier: &str, since: Option<&str>) -> Result<String, String> {
        match self.take(identifier, since.and_then(slack_ms)).await {
            Ok(reply) => reply,
            Err(error) => {
                (self.deps.on_fatal)(&error);
                Err("Fleet cannot read its database.".to_string())
            }
        }
    }

    fn halted(&self) -> Result<bool, StorageError> {
        Ok(self.stopped.get() || self.storage().paused()?)
    }

    /// Reads `identifier` for a fix, after the pause and key checks.
    async fn read_fix(&self, identifier: &str) -> Result<Result<FixRead, String>, StorageError> {
        if self.halted()? {
            return Ok(Err("Fleet is paused.".to_string()));
        }
        let Ok(key) = self.key().await else {
            return Ok(Err("Linear is not set up.".to_string()));
        };
        let data = match self
            .graphql(&key, FIX_READ, json!({ "id": identifier }))
            .await
        {
            Ok(data) => data,
            Err(error) if error.contains("Entity not found") => {
                return Ok(Err(format!("{identifier} is not in Linear.")));
            }
            Err(error) => {
                self.log(&format!("linear: fix {identifier} not read: {error}"));
                return Ok(Err(UNREADABLE.to_string()));
            }
        };
        if data["issue"].is_null() {
            return Ok(Err(format!("{identifier} is not in Linear.")));
        }
        let (Some(viewer), Ok(found)) = (
            data["viewer"]["id"].as_str(),
            serde_json::from_value::<FixIssue>(data["issue"].clone()),
        ) else {
            self.log(&format!("linear: fix {identifier}: invalid reply"));
            return Ok(Err(UNREADABLE.to_string()));
        };
        Ok(Ok(FixRead {
            key,
            viewer: viewer.to_string(),
            found,
        }))
    }

    /// The checks every fix makes; `changed` says why the content no longer stands, in
    /// its place among them.
    fn fix_checks(
        &self,
        read: &FixRead,
        changed: impl FnOnce(&FixIssue) -> Option<String>,
    ) -> Result<Result<FixPlan, String>, StorageError> {
        let found = &read.found;
        let name = found.issue.identifier.clone();
        let Some(project) = self.project_of_team(&found.team.key) else {
            return Ok(Err(format!(
                "{name} is in team {}, which no Fleet project takes.",
                found.team.key
            )));
        };
        if !self.live(&project.slug) {
            return Ok(Err(format!(
                "project {} does not start Linear tickets.",
                project.slug
            )));
        }
        if has_label(&found.issue.labels, SKIP_LABEL) {
            return Ok(Err(format!("{name} has the {SKIP_LABEL} label.")));
        }
        if let Some(held) = self.held_locally(found)? {
            return Ok(Err(held));
        }
        if found
            .assignee
            .as_ref()
            .is_some_and(|assignee| assignee.id != read.viewer)
        {
            return Ok(Err(format!("{name} is assigned to someone else.")));
        }
        let kind = found.issue.state.kind.clone().unwrap_or_default();
        match kind.as_str() {
            "started" => return Ok(Err(format!("{name} is already in progress in Linear."))),
            "completed" | "canceled" => {
                return Ok(Err(format!("{name} is {kind} in Linear.")));
            }
            _ => {}
        }
        let Some(todo) = found
            .team
            .states
            .nodes
            .iter()
            .min_by(|a, b| a.position.total_cmp(&b.position))
        else {
            return Ok(Err(format!("team {} has no Todo state.", found.team.key)));
        };
        if let Some(changed) = changed(found) {
            return Ok(Err(changed));
        }
        Ok(Ok(FixPlan {
            project,
            todo: todo.id.clone(),
            kind,
        }))
    }

    /// Why a Desktop mission or Fleet's own intake already holds the issue, from local state.
    fn held_locally(&self, found: &FixIssue) -> Result<Option<String>, StorageError> {
        let name = &found.issue.identifier;
        if self
            .storage()
            .mission(&found.id)?
            .is_some_and(|mission| mission.managed || mission.abandoned)
        {
            return Ok(Some(format!("{name} belongs to a Desktop mission.")));
        }
        if self.storage().ticket(&found.id)?.is_some_and(|ticket| {
            LIVE.contains(&ticket.state) || ticket.state == TicketState::Queued
        }) {
            return Ok(Some(format!("Fleet already works on {name}.")));
        }
        Ok(None)
    }

    /// The grant this fix records for the intake, fresh from `created_at`.
    fn fix_grant(&self, read: &FixRead, plan: &FixPlan, created_at: String) -> FixGrant {
        FixGrant {
            ticket_id: read.found.id.clone(),
            identifier: read.found.issue.identifier.clone(),
            project: plan.project.slug.clone(),
            team: read.found.team.key.clone(),
            content: fix_hash(&snapshot_text(&read.found.issue)),
            reopened: false,
            created_at,
            grant_id: crate::ids::uuid_v4(),
        }
    }

    /// Assigns the issue to the viewer when nobody holds it and moves it to Todo when needed.
    async fn fix_update(&self, read: &FixRead, plan: &FixPlan) -> Updated {
        let name = &read.found.issue.identifier;
        let mut input = serde_json::Map::new();
        if read.found.assignee.is_none() {
            input.insert("assigneeId".into(), json!(read.viewer));
        }
        if plan.kind != "unstarted" {
            input.insert("stateId".into(), json!(plan.todo));
        }
        if input.is_empty() {
            return Updated::Done;
        }
        let took = self
            .graphql(
                &read.key,
                FIX_TAKE,
                json!({ "id": read.found.id, "input": input }),
            )
            .await;
        match took {
            Ok(data) if data["issueUpdate"]["success"] == true => Updated::Done,
            Ok(_) => {
                self.log(&format!("linear: fix {name}: the update did not succeed"));
                Updated::Refused
            }
            Err(error) => {
                self.log(&format!("linear: fix {name} not updated: {error}"));
                Updated::Lost
            }
        }
    }

    async fn take(
        &self,
        identifier: &str,
        since: Option<i64>,
    ) -> Result<Result<String, String>, StorageError> {
        let read = match self.read_fix(identifier).await? {
            Ok(read) => read,
            Err(refused) => return Ok(Err(refused)),
        };
        let name = read.found.issue.identifier.clone();
        let edited = |at: &str| since.is_some_and(|since| parse_ms(at).is_none_or(|at| at > since));
        let plan = match self.fix_checks(&read, |found| {
            (edited(&found.issue.updated_at)
                || found
                    .issue
                    .comments
                    .nodes
                    .iter()
                    .any(|comment| edited(&comment.created_at)))
            .then(|| {
                format!("{name} changed after your message: read it, then send the fix again.")
            })
        })? {
            Ok(plan) => plan,
            Err(refused) => return Ok(Err(refused)),
        };
        let grant = self.fix_grant(&read, &plan, self.iso());
        self.storage().grant_fix(&grant)?;
        if self.halted()? {
            self.storage().withdraw_fix_grant(&grant)?;
            return Ok(Err("Fleet is paused.".to_string()));
        }
        if !matches!(self.fix_update(&read, &plan).await, Updated::Done) {
            self.storage().withdraw_fix_grant(&grant)?;
            return Ok(Err(format!("Linear refused to update {name}.")));
        }
        self.log(&format!("linear: {name} fix granted by the owner"));
        self.ended.notify_one();
        Ok(Ok(format!("Fixing {name}: Fleet starts it after triage.")))
    }

    fn late(&self, deadline: i64) -> bool {
        (self.now)() >= deadline
    }

    /// Whether the team keyed `key` maps a live Fleet project.
    pub(super) fn team_takes(&self, key: &str) -> bool {
        self.project_of_team(key)
            .is_some_and(|project| self.live(&project.slug))
    }

    /// Why a keyless fix in team `team`, due by ts `since`, may not be created now: the
    /// owner's reply.
    fn fix_stop(&self, team: &str, since: &str) -> Option<String> {
        let refused = |why: &str| Some(format!("Not started: {why}"));
        let Some(deadline) = fix_deadline(since) else {
            return refused(INVALID_FIX);
        };
        match self.halted() {
            Err(error) => {
                (self.deps.on_fatal)(&error);
                refused("Fleet cannot read its database.")
            }
            Ok(true) => refused("Fleet is paused."),
            Ok(false) if self.late(deadline) => Some(FIX_LATE.to_string()),
            Ok(false) if !self.team_takes(team) => refused(&format!(
                "team {team} is not a team Fleet takes tickets from."
            )),
            Ok(false) => None,
        }
    }

    /// Checks a keyless fix's draft may be created now: the team id; `Ok(None)` when
    /// Linear cannot answer yet; else the owner's refusal.
    pub async fn fix_preflight(&self, team: &str, since: &str) -> Result<Option<String>, String> {
        let refused = |why: &str| Err(format!("Not started: {why}"));
        if let Some(stop) = self.fix_stop(team, since) {
            return Err(stop);
        }
        let Ok(key) = self.key().await else {
            return refused("Linear is not set up.");
        };
        let data = match self.graphql(&key, FIX_TEAM, json!({ "key": team })).await {
            Ok(data) => data,
            Err(error) => {
                self.log(&format!("linear: fix team {team} not read: {error}"));
                return Ok(None);
            }
        };
        let nodes = data["teams"]["nodes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let found: Vec<&Value> = nodes.iter().filter(|node| node["key"] == team).collect();
        let [found] = found.as_slice() else {
            return refused(&format!("Linear has no team {team}."));
        };
        let Some(id) = found["id"].as_str() else {
            self.log(&format!("linear: fix team {team}: invalid reply"));
            return Ok(None);
        };
        if found["states"]["nodes"]
            .as_array()
            .is_none_or(|states| states.is_empty())
        {
            return refused(&format!("team {team} has no Todo state."));
        }
        // The team read may outlast the pause, the deadline or the project's mapping.
        if let Some(stop) = self.fix_stop(team, since) {
            return Err(stop);
        }
        Ok(Some(id.to_string()))
    }

    /// Asks Linear to create `draft` with the id `id` Fleet stored first, in team id `team`,
    /// with no assignee, priority or label, before the deadline of ts `since`. Only Linear's
    /// explicit success with that id, or its explicit rejection, settles the create.
    pub async fn fix_create_issue(
        &self,
        id: &str,
        team: &str,
        draft: &FixDraft,
        since: &str,
    ) -> FixCreateOutcome {
        let Ok(key) = self.key().await else {
            return FixCreateOutcome::Refused;
        };
        // The key read may outlast the pause, the deadline or the project's mapping.
        if let Some(stop) = self.fix_stop(&draft.team, since) {
            return FixCreateOutcome::Stopped(stop);
        }
        let input = json!({
            "id": id, "teamId": team, "title": draft.title, "description": draft.description,
        });
        let Ok(data) = self
            .graphql_reply(&key, FIX_CREATE, json!({ "input": input }))
            .await
        else {
            return FixCreateOutcome::Unknown;
        };
        let payload = &data["data"]["issueCreate"];
        let issue = &payload["issue"];
        if payload["success"] == true && issue["id"] == id {
            let text = |value: &Value| value.as_str().map(str::to_string);
            return match (
                text(&issue["identifier"]),
                text(&issue["url"]),
                text(&issue["team"]["id"]),
                text(&issue["title"]),
                text(&issue["description"]),
            ) {
                (Some(key), Some(url), Some(team), Some(title), Some(description)) => {
                    self.log(&format!("linear: {key} created for the owner's fix"));
                    FixCreateOutcome::Created(FixCreated {
                        key,
                        url,
                        team,
                        title,
                        description,
                    })
                }
                _ => FixCreateOutcome::Unknown,
            };
        }
        let errors = data["errors"].as_array();
        let validation = data["data"].is_null()
            && errors.is_some_and(|errors| {
                !errors.is_empty()
                    && errors.iter().all(|error| {
                        error["path"].is_null()
                            && matches!(
                                error["extensions"]["code"].as_str(),
                                Some("GRAPHQL_PARSE_FAILED" | "GRAPHQL_VALIDATION_FAILED")
                            )
                    })
            });
        if validation
            || (payload["success"] == false
                && issue.is_null()
                && errors.is_none_or(|errors| errors.is_empty()))
        {
            self.log("linear: the fix's ticket was refused");
            return FixCreateOutcome::Refused;
        }
        FixCreateOutcome::Unknown
    }

    /// Reads the issue Fleet asked Linear to create, by the id it chose.
    pub async fn fix_lookup(&self, id: &str) -> FixLookup {
        let Ok(key) = self.key().await else {
            return FixLookup::Unknown;
        };
        let data = match self.graphql(&key, FIX_LOOKUP, json!({ "id": id })).await {
            Ok(data) => data,
            Err(error) if error.contains("Entity not found") => return FixLookup::Missing,
            Err(error) => {
                self.log(&format!("linear: fix issue {id} not read: {error}"));
                return FixLookup::Unknown;
            }
        };
        let Some(issue) = data.get("issue") else {
            self.log(&format!("linear: fix issue {id}: invalid reply"));
            return FixLookup::Unknown;
        };
        if issue.is_null() {
            return FixLookup::Missing;
        }
        match (issue["identifier"].as_str(), issue["url"].as_str()) {
            (Some(key), Some(url)) if issue["id"] == id => FixLookup::Found {
                key: key.to_string(),
                url: url.to_string(),
            },
            _ => FixLookup::Unknown,
        }
    }

    /// Takes the issue Fleet created for a keyless fix: the owner's reply.
    pub async fn fix_take(&self, take: &TakeFix, owner_only: OwnerOnlyFn) -> String {
        match self.take_created(take, owner_only).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(refused)) => format!("Not started: {refused}"),
            Err(error) => {
                (self.deps.on_fatal)(&error);
                "Not started: Fleet cannot read its database.".to_string()
            }
        }
    }

    async fn take_created(
        &self,
        take: &TakeFix,
        owner_only: OwnerOnlyFn,
    ) -> Result<Result<String, String>, StorageError> {
        if let Err(invalid) = take_fix(take) {
            return Ok(Err(invalid));
        }
        let Some(deadline) = fix_deadline(&take.since) else {
            return Ok(Err(INVALID_FIX.to_string()));
        };
        let late = || Ok(Ok(FIX_LATE.to_string()));
        if self.late(deadline) {
            return late();
        }
        let read = match self.read_fix(&take.issue_id).await? {
            Ok(read) => read,
            Err(refused) => return Ok(Err(refused)),
        };
        let name = read.found.issue.identifier.clone();
        let plan = match self.fix_checks(&read, |found| {
            let same = found.id == take.issue_id
                && found.team.id == take.team_id
                && found.issue.title == take.title
                && found.issue.description.as_deref() == Some(take.description.as_str())
                && found.priority == Some(0.0)
                && found.issue.labels.nodes.is_empty()
                && found.issue.parent.is_none()
                && found.issue.children.nodes.is_empty()
                && !found.issue.children.page_info.has_next_page
                && found.issue.comments.nodes.is_empty()
                && !found.issue.comments.page_info.has_next_page;
            (!same).then(|| {
                format!("{name} changed before Fleet took it: read it, then send @fleet fix in the thread.")
            })
        })? {
            Ok(plan) => plan,
            Err(refused) => return Ok(Err(refused)),
        };
        // The thread is read again after the issue, as close to the grant as Slack allows.
        let direct = take.direct && owner_only().await;
        if self.halted()? {
            return Ok(Err("Fleet is paused.".to_string()));
        }
        if self.late(deadline) {
            return late();
        }
        let team = &read.found.team.key;
        // The team must still map the live project the checks chose, not just any project.
        let same_project = self
            .project_of_team(team)
            .is_some_and(|project| project.slug == plan.project.slug);
        if !same_project || !self.live(&plan.project.slug) {
            return Ok(Err(format!(
                "team {team} is not a team Fleet takes tickets from."
            )));
        }
        // A Desktop import or the intake may have taken the issue during the thread read.
        if let Some(held) = self.held_locally(&read.found)? {
            return Ok(Err(held));
        }
        let grant = if direct {
            // The grant ends with the fix's deadline, two hours after the owner's message.
            let grant = self.fix_grant(&read, &plan, iso_string(deadline - FIX_GRANT_TTL_MS));
            self.storage().grant_fix(&grant)?;
            if self.halted()? {
                self.storage().withdraw_fix_grant(&grant)?;
                return Ok(Err("Fleet is paused.".to_string()));
            }
            Some(grant)
        } else {
            None
        };
        let updated = self.fix_update(&read, &plan).await;
        if let Some(grant) = grant.filter(|_| !matches!(updated, Updated::Done)) {
            self.storage().withdraw_fix_grant(&grant)?;
        }
        match updated {
            Updated::Done => {}
            Updated::Refused => return Ok(Err(format!("Linear refused to update {name}."))),
            Updated::Lost => {
                return Ok(Ok(format!(
                    "Not sure Fleet took {name}: check it in Linear."
                )));
            }
        }
        self.ended.notify_one();
        Ok(Ok(if direct {
            self.log(&format!("linear: {name} fix granted by the owner"));
            format!("Fixing {name}: Fleet starts it after triage.")
        } else {
            self.log(&format!("linear: {name} taken for the owner's fix"));
            format!("Took {name}: Fleet asks you before fixing it.")
        }))
    }

    /// The fresh grant for this ticket, project and team, while the intake may act on it.
    fn usable_grant(
        &self,
        ticket_id: &str,
        project: &str,
        team: &str,
    ) -> Result<Option<FixGrant>, StorageError> {
        let Some(grant) = self.storage().fix_grant(ticket_id)? else {
            return Ok(None);
        };
        let fresh =
            parse_ms(&grant.created_at).is_some_and(|at| (self.now)() - at < FIX_GRANT_TTL_MS);
        if !fresh
            || grant.project != project
            || grant.team != team
            || !self.live(project)
            || self.halted()?
            || self
                .storage()
                .mission(ticket_id)?
                .is_some_and(|mission| mission.managed || mission.abandoned)
        {
            return Ok(None);
        }
        Ok(Some(grant))
    }

    /// Whether a grant stands for this ticket's triaged content, team and project.
    pub(super) fn grant_for(&self, ticket: &TicketRecord) -> Result<bool, StorageError> {
        let Some(snapshot) = ticket.snapshot.as_deref() else {
            return Ok(false);
        };
        Ok(self
            .usable_grant(&ticket.id, &ticket.project, &ticket.team)?
            .is_some_and(|grant| grant.content == fix_hash(snapshot)))
    }

    /// Whether a grant may reopen this settled ticket now; it may only once.
    pub(super) fn grant_reopens(
        &self,
        ticket: &TicketRecord,
        team: &str,
        project: &str,
    ) -> Result<bool, StorageError> {
        Ok(self
            .usable_grant(&ticket.id, project, team)?
            .is_some_and(|grant| !grant.reopened))
    }

    /// Answers `go` on the ticket's open question for the owner when a grant stands.
    pub(super) fn grant_answers(
        &self,
        ticket: &TicketRecord,
        question: &str,
    ) -> Result<(), StorageError> {
        if !self.grant_for(ticket)? {
            return Ok(());
        }
        let answer = QuestionAnswer {
            key: Some("go".to_string()),
            text: None,
            at: self.iso(),
        };
        if self
            .storage()
            .answer_question_by(question, &answer, "owner")?
        {
            self.log(&format!(
                "linear: {} approved by the owner's fix",
                ticket.identifier
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::fix_hash;

    #[test]
    fn the_hash_blanks_only_the_state_name_of_the_state_line() {
        let todo = "ENG-1 Fix\nURL: u\nState: Todo · Priority: High\nLabels: \n\nDescription:\nState: A · Priority: B";
        assert_eq!(
            fix_hash(todo),
            fix_hash(&todo.replace("State: Todo", "State: Backlog"))
        );
        for changed in [
            todo.replace("High", "Low"),
            todo.replace("ENG-1 Fix", "ENG-1 Fix it"),
            todo.replace("State: A", "State: C"),
            todo.replace("Labels: ", "Labels: bug"),
        ] {
            assert_ne!(fix_hash(todo), fix_hash(&changed), "{changed}");
        }
    }
}
