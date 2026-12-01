use super::blocks::{SECTION_MAX, bold, flat, link, text};
use super::redact::redact;
use crate::board::keys::EntryKind;
use crate::board::model::{BoardAgent, BoardPane, PrOverview, ReviewWatch, Snapshot};
use crate::board::render::{
    AgentState, PR_ROWS, agent_facts, agent_state, brief_text, clean, has_reviews, hidden_needs,
    home_path, hours_away, listed_requests, ms_of, need_count, needs_you, pr_counts, pr_detail,
    pr_notes, pr_tail, request_detail, request_stage, requests_count, review_count, review_detail,
    rounded_mb, try_clock, watched_stage, watchers_text,
};
use crate::board::topic::{Stage, Topic, matches, topics};
use serde_json::{Value, json};

const NAME_MAX: usize = 90;
const LINE_MAX: usize = 300;
const SHOWN_MAX: usize = 15;
const DECIDED_MAX: usize = 5;
const BLOCKS_MAX: usize = 50;

fn emoji(name: &str) -> Value {
    json!({ "type": "emoji", "name": name })
}

fn dim(value: &str) -> Value {
    json!({ "type": "text", "text": redact(value), "style": { "italic": true } })
}

fn size(line: &[Value]) -> usize {
    line.iter()
        .filter_map(|element| element["text"].as_str())
        .map(|text| text.chars().count() + 1)
        .sum()
}

fn section(elements: Vec<Value>) -> Value {
    json!({
        "type": "rich_text",
        "elements": [{ "type": "rich_text_section", "elements": elements }],
    })
}

fn rich(lines: Vec<Vec<Value>>) -> Vec<Value> {
    let mut blocks = Vec::new();
    let mut elements: Vec<Value> = Vec::new();
    let mut used = 0;
    for line in lines {
        let needed = size(&line);
        if !elements.is_empty() && used + needed > SECTION_MAX {
            blocks.push(section(std::mem::take(&mut elements)));
            used = 0;
        }
        if !elements.is_empty() {
            elements.push(text("\n"));
        }
        used += needed;
        elements.extend(line);
    }
    if !elements.is_empty() {
        blocks.push(section(elements));
    }
    blocks
}

fn capped<T>(items: &[T], line: impl Fn(&T) -> Vec<Value>) -> Vec<Vec<Value>> {
    let mut lines: Vec<Vec<Value>> = items.iter().take(SHOWN_MAX).map(line).collect();
    lines.extend(more(items.len().saturating_sub(SHOWN_MAX)));
    lines
}

fn heading(title: &str, count: Option<usize>) -> Vec<Value> {
    let mut line = vec![bold(title)];
    if let Some(count) = count {
        line.push(dim(&format!("  {count}")));
    }
    line
}

fn more(hidden: usize) -> Option<Vec<Value>> {
    (hidden > 0).then(|| vec![dim(&format!("+{hidden} more"))])
}

fn stage_emoji(topic: &Topic) -> &'static str {
    match (topic.stage, topic.kind) {
        (Stage::Needs, EntryKind::Unknown) => "warning",
        (Stage::Needs, EntryKind::Blocked) => "octagonal_sign",
        (Stage::Needs, _) => "raising_hand",
        (Stage::Triage, _) => "inbox_tray",
        (Stage::Progress, _) => "large_yellow_circle",
        (Stage::Checks, _) => "hourglass_flowing_sand",
        (Stage::Review, _) => "eyes",
        (Stage::Done, _) => "white_check_mark",
        (Stage::Failed, _) => "x",
    }
}

fn pr_url(topic: &Topic) -> Option<&str> {
    let mut urls = topic
        .members
        .iter()
        .filter_map(|member| member.thread.pr.as_ref()?.url.as_deref());
    let first = urls.next()?;
    urls.all(|url| url == first).then_some(first)
}

fn topic_lines(topic: &Topic) -> Vec<Vec<Value>> {
    let name = flat(&topic.name, NAME_MAX);
    let mut line = vec![emoji(stage_emoji(topic)), text(" ")];
    line.push(match pr_url(topic) {
        Some(url) => link(url, &name, true),
        None => bold(&name),
    });
    if !topic.fact.is_empty() {
        let fact = format!("  {}", flat(&topic.fact, LINE_MAX));
        line.push(match topic.stage {
            Stage::Needs | Stage::Failed => text(&fact),
            _ => dim(&fact),
        });
    }
    if let Some(age) = &topic.age {
        line.push(dim(&format!(" · {age}")));
    }
    let mut lines = vec![line];
    // A one-shot's request can quote private text: it stays off Slack.
    if topic.stage == Stage::Needs
        && !topic.id.starts_with("oneshot:")
        && let Some(excerpt) = &topic.excerpt
    {
        lines.push(vec![text("      "), dim(&flat(excerpt, NAME_MAX * 2))]);
    }
    lines
}

fn pane_emoji(state: &str) -> &'static str {
    match state {
        "working" => "large_yellow_circle",
        "blocked" => "red_circle",
        "done" => "large_blue_circle",
        "idle" => "large_green_circle",
        "unreadable" => "red_circle",
        _ => "white_circle",
    }
}

fn pane_line(pane: &BoardPane, path: &dyn Fn(&str) -> String) -> Vec<Value> {
    let mut facts = format!(
        " · {} · {} · {}",
        pane.state,
        clean(&pane.harness),
        path(&pane.cwd)
    );
    if let Some(pending) = &pane.pending {
        facts.push_str(&format!(" · pending ({})", clean(pending)));
    }
    vec![
        emoji(pane_emoji(&pane.state)),
        text(" "),
        bold(&flat(&pane.name, NAME_MAX)),
        dim(&flat(&facts, LINE_MAX)),
    ]
}

fn agent_emoji(agent: &BoardAgent) -> &'static str {
    match agent_state(agent) {
        AgentState::None => "white_circle",
        AgentState::Running => "large_yellow_circle",
        AgentState::Ok => "large_green_circle",
        AgentState::Error => "red_circle",
    }
}

fn pull(repo: &str, number: i64, state: &str, detail: &str) -> Vec<Value> {
    let repo = clean(repo);
    vec![
        text("    "),
        link(
            &format!("https://github.com/{repo}/pull/{number}"),
            &format!("{repo}#{number}"),
            false,
        ),
        text(&format!("  {}", clean(state))),
        dim(&flat(detail, LINE_MAX)),
    ]
}

fn review_lines(snapshot: &Snapshot) -> Vec<Vec<Value>> {
    let mut lines = vec![heading("Reviews", None)];
    let listed = listed_requests(snapshot);
    match &snapshot.reviews {
        Some(ReviewWatch::Error { error }) => lines.push(vec![
            text("review-watch"),
            dim(&format!("  unreadable: {}", flat(error, LINE_MAX))),
        ]),
        Some(ReviewWatch::Watch {
            off,
            watched,
            prs,
            more: hidden,
            watchers,
        }) => {
            let off = if *off { " · off" } else { "" };
            let health = watchers_text(watchers);
            lines.push(vec![
                text("review-watch"),
                dim(&format!("  {watched} watched{off}{health}")),
            ]);
            lines.extend(prs.iter().zip(listed.absorbed.iter()).take(SHOWN_MAX).map(
                |(pr, request)| {
                    pull(
                        &pr.repo,
                        pr.number,
                        &watched_stage(pr, *request),
                        &pr_detail(pr),
                    )
                },
            ));
            lines.extend(more(prs.len().saturating_sub(SHOWN_MAX) + hidden));
        }
        None => {}
    }
    {
        // Repo, number, stage and head only: never a request's own text.
        if !listed.active.is_empty() || listed.more > 0 {
            lines.push(vec![
                text("slack requests"),
                dim(&format!("  {}", requests_count(&listed))),
            ]);
            lines.extend(capped(&listed.active, |request| {
                pull(
                    &request.repo,
                    request.number,
                    &request_stage(request),
                    &format!("  {}", request_detail(request)),
                )
            }));
        }
    }
    if let Some(reviews) = &snapshot.pr_reviews {
        lines.push(vec![
            text("fleet"),
            dim(&format!("  {}", review_count(reviews))),
        ]);
        lines.extend(capped(reviews, |review| {
            pull(
                &review.repo,
                review.number,
                &review.state,
                &format!("  {}", review_detail(review)),
            )
        }));
    }
    lines
}

pub fn topo_blocks(
    snapshot: &Snapshot,
    filter: Option<&str>,
    home: Option<&str>,
) -> Result<Option<Vec<Value>>, String> {
    let time = try_clock(&snapshot.timezone).map_err(|error| error.to_string())?;
    let now = ms_of(&snapshot.at);
    // A thread's note is agent-written and can quote private text: it stays off
    // Slack, like a one-shot's request.
    let mut quiet = snapshot.clone();
    for thread in &mut quiet.threads.items {
        thread.note = None;
        thread.note_at = None;
    }
    let all = topics(&quiet);
    let shown: Vec<&Topic> = all
        .list
        .iter()
        .filter(|topic| filter.is_none_or(|wanted| matches(topic, wanted)))
        .collect();
    if filter.is_some() && shown.is_empty() {
        return Ok(None);
    }
    let work = all.list.iter().filter(|topic| topic.is_work()).count();
    let mut top = vec![
        bold("fleet"),
        dim(&format!(
            " · {} · {work} work item{}",
            time.at(&snapshot.at),
            if work == 1 { "" } else { "s" }
        )),
    ];
    if snapshot.paused {
        top.extend([text(" · "), emoji("double_vertical_bar"), bold(" paused")]);
    }
    let needing = need_count(snapshot, &all);
    if needing > 0 {
        top.extend([
            text(" · "),
            emoji("raising_hand"),
            bold(&format!(" {}", needs_you(needing))),
        ]);
    }
    top.push(dim(&format!(" · daemon {} MB", rounded_mb(snapshot))));
    let mut blocks = rich(vec![top]);
    blocks.push(json!({ "type": "divider" }));
    let hidden = hidden_needs(snapshot);
    for stage in Stage::ALL {
        let group: Vec<&Topic> = shown
            .iter()
            .copied()
            .filter(|topic| topic.stage == stage)
            .collect();
        let needs = stage == Stage::Needs && filter.is_none();
        if group.is_empty() && !needs {
            continue;
        }
        let extra = if needs { hidden } else { 0 };
        let mut lines = vec![heading(stage.title(), Some(group.len() + extra))];
        if group.is_empty() {
            lines.push(vec![dim("Nothing needs you.")]);
        }
        for topic in group.iter().take(SHOWN_MAX) {
            lines.extend(topic_lines(topic));
        }
        lines.extend(more(group.len().saturating_sub(SHOWN_MAX) + extra));
        if needs && !snapshot.decided.is_empty() {
            lines.push(vec![
                emoji("robot_face"),
                text(" Décidé pour toi"),
                dim(&format!(" · {} · 24 h", snapshot.decided.len())),
            ]);
            for decision in snapshot.decided.iter().take(DECIDED_MAX) {
                lines.push(vec![
                    text("      "),
                    dim(&format!(
                        "{} {} · {} → {}",
                        time.at(&decision.at),
                        clean(&decision.by),
                        flat(&decision.what, NAME_MAX),
                        flat(&decision.answer, NAME_MAX)
                    )),
                ]);
            }
            lines.extend(more(snapshot.decided.len().saturating_sub(DECIDED_MAX)));
        }
        blocks.extend(rich(lines));
        if needs && let Some(Some(prs)) = &snapshot.prs {
            blocks.extend(pr_blocks(snapshot, prs, now));
        }
    }
    if filter.is_some() {
        return Ok(Some(fitted(blocks)));
    }
    let mut rest = Vec::new();
    if !all.others.is_empty() {
        let path = home_path(home);
        let mut lines = vec![heading("Other panes", Some(all.others.len()))];
        lines.extend(capped(&all.others, |pane| pane_line(pane, &path)));
        rest.extend(rich(lines));
    }
    if !snapshot.agents.is_empty() {
        let mut lines = vec![heading("Agents", Some(snapshot.agents.len()))];
        lines.extend(capped(&snapshot.agents, |agent| {
            vec![
                emoji(agent_emoji(agent)),
                text(" "),
                bold(&flat(&agent.name, NAME_MAX)),
                dim(&flat(&format!(" · {}", agent_facts(agent, now)), LINE_MAX)),
            ]
        }));
        rest.extend(rich(lines));
    }
    if has_reviews(snapshot) {
        rest.extend(rich(review_lines(snapshot)));
    }
    if let Some(brief) = &snapshot.brief {
        let mut lines = vec![
            heading("Brief", None),
            vec![dim(&format!(
                "away {} h, since {}",
                hours_away(&brief.since, &brief.until),
                time.day(&brief.since)
            ))],
        ];
        lines.extend(capped(&brief_text(brief), |line| {
            vec![text(&flat(line, LINE_MAX))]
        }));
        lines.extend(capped(&brief.changes, |change| {
            vec![text(&format!("· {}", flat(change, LINE_MAX)))]
        }));
        rest.extend(rich(lines));
    }
    if !rest.is_empty() {
        blocks.push(json!({ "type": "divider" }));
        blocks.extend(rest);
    }
    Ok(Some(fitted(blocks)))
}

/// The cuts of a Slack PR row (link label, title, fact, thread and age): at most 254
/// characters, so a group of `PR_ROWS` rows stays inside one rich-text block.
const PR_LABEL_MAX: usize = 60;
const PR_TITLE_MAX: usize = 80;
const PR_FACT_MAX: usize = 40;
const PR_TAIL_MAX: usize = 70;

/// The `Pull requests` section: a title block, then one block per group.
fn pr_blocks(snapshot: &Snapshot, prs: &PrOverview, now: i64) -> Vec<Value> {
    let mut top = vec![heading("Pull requests", None)];
    top[0].push(dim(&format!("  {}", pr_counts(prs))));
    for note in pr_notes(snapshot, prs, now) {
        top.push(vec![dim(&note)]);
    }
    let mut blocks = rich(top);
    for group in prs.groups.iter().filter(|group| group.count > 0) {
        let mut lines = vec![heading(&flat(&group.title, NAME_MAX), Some(group.count))];
        if group.key != "progress" {
            for row in group.items.iter().take(PR_ROWS) {
                lines.push(vec![
                    link(
                        &row.url,
                        &flat(&format!("{}#{}", row.repo, row.number), PR_LABEL_MAX),
                        false,
                    ),
                    text(&format!("  {}", flat(&row.title, PR_TITLE_MAX))),
                    dim(format!(
                        "  {} {}",
                        flat(&row.fact, PR_FACT_MAX),
                        flat(&pr_tail(group, row, now), PR_TAIL_MAX)
                    )
                    .trim_end()),
                ]);
            }
            lines.extend(more(group.count.saturating_sub(PR_ROWS)));
        }
        blocks.extend(rich(lines));
    }
    blocks
}

fn fitted(mut blocks: Vec<Value>) -> Vec<Value> {
    if blocks.len() > BLOCKS_MAX {
        let hidden = blocks.len() - (BLOCKS_MAX - 1);
        blocks.truncate(BLOCKS_MAX - 1);
        blocks.extend(rich(vec![vec![dim(&format!("{hidden} more blocks"))]]));
    }
    blocks
}
