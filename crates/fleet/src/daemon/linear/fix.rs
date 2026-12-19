//! The owner's `@fleet fix`: Fleet takes the Linear ticket (assigns it to the
//! owner and moves it to the team's Todo when needed) and records a grant that
//! answers the intake's own approval question once, like the owner's click.
use super::*;
use crate::storage::db::{FixGrant, QuestionAnswer};
use crate::time::parse_ms;

pub const FIX_GRANT_TTL_MS: i64 = 2 * 3600 * 1000;
const FIX_READ: &str = "query FixRead($id: String!) { viewer { id } issue(id: $id) { id identifier title description url updatedAt priorityLabel state { name type } labels { nodes { name } } parent { identifier title } children(first: 50) { nodes { identifier title state { name } } pageInfo { hasNextPage } } comments(first: 50) { nodes { body createdAt user { name } } pageInfo { hasNextPage } } assignee { id } team { id key states(filter: { type: { eq: \"unstarted\" } }) { nodes { id name position } } } } }";
const FIX_TAKE: &str = "mutation FixTake($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }";
const UNREADABLE: &str = "Linear cannot be read now.";
const PRIORITY: &str = " · Priority: ";

#[derive(Debug, Deserialize)]
struct FixTeam {
    key: String,
    states: Nodes<Started>,
}

#[derive(Debug, Deserialize)]
struct FixIssue {
    id: String,
    assignee: Option<IdRef>,
    team: FixTeam,
    #[serde(flatten)]
    issue: Issue,
}

/// The snapshot's hash with the state name blanked, so Fleet's own move to Todo
/// keeps the grant while every other change (priority included) breaks it.
/// Milliseconds of a Slack ts (`1734567890.123456`).
fn slack_ms(ts: &str) -> Option<i64> {
    let (seconds, micros) = ts.split_once('.').unwrap_or((ts, "0"));
    let micros = format!("{micros:0<6}");
    Some(seconds.parse::<i64>().ok()? * 1000 + micros.get(..3)?.parse::<i64>().ok()?)
}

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

    async fn take(
        &self,
        identifier: &str,
        since: Option<i64>,
    ) -> Result<Result<String, String>, StorageError> {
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
        if self
            .storage()
            .mission(&found.id)?
            .is_some_and(|mission| mission.managed || mission.abandoned)
        {
            return Ok(Err(format!("{name} belongs to a Desktop mission.")));
        }
        if found
            .assignee
            .as_ref()
            .is_some_and(|assignee| assignee.id != viewer)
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
        let edited = |at: &str| since.is_some_and(|since| parse_ms(at).is_none_or(|at| at > since));
        if edited(&found.issue.updated_at)
            || found
                .issue
                .comments
                .nodes
                .iter()
                .any(|comment| edited(&comment.created_at))
        {
            return Ok(Err(format!(
                "{name} changed after your message: read it, then send the fix again."
            )));
        }
        if self.storage().ticket(&found.id)?.is_some_and(|ticket| {
            LIVE.contains(&ticket.state) || ticket.state == TicketState::Queued
        }) {
            return Ok(Err(format!("Fleet already works on {name}.")));
        }
        self.storage().grant_fix(&FixGrant {
            ticket_id: found.id.clone(),
            identifier: name.clone(),
            project: project.slug.clone(),
            team: found.team.key.clone(),
            content: fix_hash(&snapshot_text(&found.issue)),
            reopened: false,
            created_at: self.iso(),
        })?;
        if self.halted()? {
            self.storage().drop_fix_grant(&found.id)?;
            return Ok(Err("Fleet is paused.".to_string()));
        }
        let mut input = serde_json::Map::new();
        if found.assignee.is_none() {
            input.insert("assigneeId".into(), json!(viewer));
        }
        if kind != "unstarted" {
            input.insert("stateId".into(), json!(todo.id));
        }
        if !input.is_empty() {
            let took = self
                .graphql(&key, FIX_TAKE, json!({ "id": found.id, "input": input }))
                .await;
            match took {
                Ok(data) if data["issueUpdate"]["success"] == true => {}
                Ok(_) => {
                    self.log(&format!("linear: fix {name}: the update did not succeed"));
                    self.storage().drop_fix_grant(&found.id)?;
                    return Ok(Err(format!("Linear refused to update {name}.")));
                }
                Err(error) => {
                    self.log(&format!("linear: fix {name} not updated: {error}"));
                    self.storage().drop_fix_grant(&found.id)?;
                    return Ok(Err(format!("Linear refused to update {name}.")));
                }
            }
        }
        self.log(&format!("linear: {name} fix granted by the owner"));
        self.ended.notify_one();
        Ok(Ok(format!("Fixing {name}: Fleet starts it after triage.")))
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
