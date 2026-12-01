//! The cockpit picture: a pure function from what the controller knows to
//! the rows of the screen.

use super::frame::{Line, flat, framed};
use super::inspect::{self, Selection};
use super::journal::Journal;
use super::series::Activity;
use crate::board::model::{
    BoardThread, ModeView, PrGroup, PrRow, Snapshot, StepEstimate, ThreadProgress,
};
use crate::board::render::{
    clean, clock, hidden_needs, need_count, pr_counts, pr_fact, pr_notes, pr_tone,
};
use crate::board::style::{Part, Tone, clip, cut, plain, shown, tone, width as text_width};
use crate::board::topic::{Stage, Topic, Topics, thread_name, topics};
use crate::time::parse_ms;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use std::cmp::Reverse;

/// The header turns stale when the last good snapshot is older than this.
pub const STALE_MS: i64 = 10_000;
/// Below this width or height the screen only says it is too small.
pub const MIN_COLUMNS: usize = 40;
pub const MIN_ROWS: usize = 10;
/// From this width on, the panels sit in two columns.
pub const WIDE_COLUMNS: usize = 100;

const FOOTER: &str = "1-6 or tab views · enter decide · q quit · r refresh";

/// The views the live cockpit switches between, in their key order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    /// What needs you, the stage counts, what fails and the newest events.
    #[default]
    Overview,
    Threads,
    /// The owner's open PRs by next action.
    Prs,
    Loops,
    /// The 24 h series and the whole Journal.
    Activity,
    /// The tail of the daemon log.
    Log,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Self::Overview,
        Self::Threads,
        Self::Prs,
        Self::Loops,
        Self::Activity,
        Self::Log,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Threads => "Threads",
            Self::Prs => "PRs",
            Self::Loops => "Loops",
            Self::Activity => "Activity",
            Self::Log => "Log",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether the tab is one list with a row cursor.
    pub fn listed(self) -> bool {
        matches!(self, Self::Threads | Self::Prs | Self::Loops)
    }

    /// The tab a digit key `1` to `6` selects.
    pub fn of_key(key: &str) -> Option<Tab> {
        let digit: usize = key.parse().ok()?;
        Self::ALL.get(digit.checked_sub(1)?).copied()
    }

    /// The tab `step` places after this one, wrapping around.
    pub fn after(self, step: isize) -> Tab {
        let count = Self::ALL.len() as isize;
        Self::ALL[(self.index() as isize + step).rem_euclid(count) as usize]
    }
}

/// Why the last fetch failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The socket is absent or refused: the daemon is down.
    Down(String),
    /// A timeout or another error.
    Failed(String),
}

/// What the picture is drawn from.
pub struct Look<'a> {
    pub snapshot: Option<&'a Snapshot>,
    /// When the last good snapshot landed, or when the session started
    /// before any did.
    pub fresh_at: i64,
    pub now: i64,
    pub problem: Option<&'a Problem>,
    pub width: usize,
    /// `None` draws every row (`--once`); `Some` fits the screen height.
    pub rows: Option<usize>,
    /// `None` draws no Activity panel (`--once`).
    pub activity: Option<&'a Activity>,
}

/// `up 3d 4h`, `up 2h 5m` or `up 7m` from `started_at` to `now`.
fn uptime(started_at: &str, now: i64) -> Option<String> {
    let minutes = (now - parse_ms(started_at)?).max(0) / 60_000;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    Some(if days > 0 {
        format!("up {days}d {hours}h")
    } else if hours > 0 {
        format!("up {hours}h {minutes}m")
    } else {
        format!("up {minutes}m")
    })
}

/// `HH:MM:SS` in the snapshot's zone, UTC when unknown.
pub(super) fn seconds_clock(timezone: Option<&str>, now: i64) -> String {
    let zone = timezone
        .and_then(|name| TimeZone::get(name).ok())
        .unwrap_or(TimeZone::UTC);
    Timestamp::from_millisecond(now).map_or_else(
        |_| "--:--:--".to_string(),
        |at| at.to_zoned(zone).strftime("%H:%M:%S").to_string(),
    )
}

/// `live`, `stale`, `down` or `loading`.
pub fn status(look: &Look) -> &'static str {
    if matches!(look.problem, Some(Problem::Down(_))) {
        "down"
    } else if look.now - look.fresh_at > STALE_MS {
        "stale"
    } else if look.snapshot.is_none() {
        "loading"
    } else {
        "live"
    }
}

/// The header pieces, each with the order it is dropped in when the line is
/// too wide: the uptime first, then the title, then the clock, so the state,
/// `paused` and the need count always show.
fn header_pieces(look: &Look, needs: Option<usize>) -> Vec<(u8, Part)> {
    let mut pieces = vec![(2, tone(Tone::Title, "fleet control"))];
    if let Some(up) = look
        .snapshot
        .and_then(|snapshot| snapshot.daemon.started_at.as_deref())
        .and_then(|started| uptime(started, look.now))
    {
        pieces.push((1, Part::Plain(up)));
    }
    pieces.push((
        3,
        Part::Plain(seconds_clock(
            look.snapshot.map(|snapshot| snapshot.timezone.as_str()),
            look.now,
        )),
    ));
    let state = status(look);
    pieces.push((
        4,
        tone(
            match state {
                "live" => Tone::Green,
                "loading" => Tone::Dim,
                _ => Tone::Red,
            },
            state,
        ),
    ));
    if look.snapshot.is_some_and(|snapshot| snapshot.paused) {
        pieces.push((4, tone(Tone::Yellow, "paused")));
    }
    if let Some(view) = look.snapshot.and_then(|snapshot| snapshot.mode.as_ref()) {
        pieces.extend(mode_pieces(view));
    }
    if let Some(needs) = needs {
        pieces.push((
            4,
            tone(
                if needs > 0 { Tone::Alert } else { Tone::Dim },
                format!("you {needs}"),
            ),
        ));
    }
    pieces
}

/// The longest held-mode reason the header shows.
const MODE_ERROR_CHARS: usize = 48;

/// `mode <name>` once `fleet.toml` has modes, a mode is held off or one waits for a restart, then whether the mode file
/// waits for a restart, why the mode is held off, and how many open sessions
/// still move onto it.
fn mode_pieces(view: &ModeView) -> Vec<(u8, Part)> {
    if view.modes.is_empty() && view.mode.is_none() && view.mode_error.is_none() && !view.pending {
        return Vec::new();
    }
    let name = view.mode.as_deref().map_or("base".to_string(), clean);
    let mut pieces = vec![(4, tone(Tone::Primary, format!("mode {name}")))];
    if view.pending {
        pieces.push((4, tone(Tone::Yellow, "mode pending restart")));
    }
    if let Some(error) = &view.mode_error {
        let error: String = clean(error).chars().take(MODE_ERROR_CHARS).collect();
        pieces.push((4, tone(Tone::Red, format!("mode held: {error}"))));
    }
    if view.stale > 0 {
        pieces.push((3, tone(Tone::Dim, format!("{} to move", view.stale))));
    }
    pieces
}

/// The widest header that fits `width`, dropping pieces in their order.
fn header(look: &Look, needs: Option<usize>, width: usize) -> Vec<Part> {
    let pieces = header_pieces(look, needs);
    let mut line = Vec::new();
    for dropped in 0..4 {
        line.clear();
        for (_, part) in pieces.iter().filter(|(order, _)| *order > dropped) {
            if !line.is_empty() {
                line.push(Part::Plain(" · ".to_string()));
            }
            line.push(part.clone());
        }
        if text_width(&plain(&line)) <= width {
            break;
        }
    }
    line
}

/// One row of a panel, with the PR it opens.
#[derive(Clone)]
struct Row {
    parts: Vec<Part>,
    /// The row with its group label, when `grouped` blanked it: the first
    /// row of a scrolled window shows it.
    labeled: Option<Vec<Part>>,
    url: Option<String>,
}

impl Row {
    fn new(parts: Vec<Part>) -> Self {
        Self {
            parts,
            labeled: None,
            url: None,
        }
    }
}

/// One panel: its title, its rows and how many rows the snapshot left out.
struct Panel {
    title: String,
    /// The tone of the title word: `Alert` when the panel asks for you.
    accent: Tone,
    /// Whether the title carries how many items the panel holds.
    counted: bool,
    /// What follows the title, such as the PR counts.
    tail: Vec<Part>,
    rows: Vec<Row>,
    more: usize,
    /// The row an empty panel shows.
    none: &'static str,
}

impl Panel {
    fn new(title: &str) -> Self {
        Self {
            title: title.to_string(),
            accent: Tone::Bold,
            counted: false,
            tail: Vec::new(),
            rows: Vec::new(),
            more: 0,
            none: "none",
        }
    }

    /// Content rows this panel would use with all the room it wants.
    fn wanted(&self) -> usize {
        (self.rows.len() + usize::from(self.more > 0)).max(1)
    }

    /// `Title N`, the word in its accent and the count dim, so the panels'
    /// contents carry the weight.
    fn label(&self) -> Vec<Part> {
        let mut label = vec![tone(self.accent, self.title.clone())];
        if self.counted {
            label.push(tone(Tone::Dim, format!(" {}", self.rows.len() + self.more)));
        }
        label.extend(self.tail.iter().cloned());
        label
    }

    /// The title and `share` content rows.
    fn lines(&self, share: usize, cursor: Option<usize>) -> Vec<Line> {
        let mut out = vec![Line::Title(self.label())];
        out.extend(self.body(share, cursor));
        out
    }

    /// `share` content rows, the last one `+N more` when rows are cut on
    /// screen or left out by the snapshot. With a cursor, every row has a
    /// two-column gutter, the selected one `›` and lit, and the window
    /// follows the cursor, `↑N more` on top when it starts past the first row.
    fn body(&self, share: usize, cursor: Option<usize>) -> Vec<Line> {
        if share == 0 {
            return Vec::new();
        }
        if self.rows.is_empty() && self.more == 0 {
            return vec![Line::Body(vec![tone(Tone::Dim, self.none)])];
        }
        let total = self.rows.len();
        let fits = total + usize::from(self.more > 0) <= share;
        let (top, count) = match (fits, cursor) {
            (true, _) => (0, total),
            (false, None) => (0, share - 1),
            (false, Some(cursor)) => window(total, self.more, share, cursor),
        };
        let mut out = Vec::new();
        if top > 0 {
            out.push(Line::Body(vec![tone(Tone::Dim, format!("↑{top} more"))]));
        }
        for (at, row) in self.rows.iter().enumerate().skip(top).take(count) {
            let parts = match &row.labeled {
                Some(labeled) if at == top => labeled,
                _ => &row.parts,
            };
            out.push(match cursor {
                Some(cursor) if cursor == at => Line::Lit(gutter("› ", parts)),
                Some(_) => Line::Body(gutter("  ", parts)),
                None => Line::Body(parts.clone()),
            });
        }
        let hidden = total - top - count + self.more;
        if hidden > 0 {
            out.push(Line::Body(vec![tone(Tone::Dim, format!("+{hidden} more"))]));
        }
        out
    }
}

/// The first row and the row count of a window of `share` lines over `total`
/// rows that shows `cursor`, when they do not all fit: the window starts at
/// the top while the cursor fits above the `+N more` line, else it ends on
/// the cursor below a `↑N more` line.
fn window(total: usize, more: usize, share: usize, cursor: usize) -> (usize, usize) {
    if cursor + 1 < share {
        return (0, share - 1);
    }
    let below = usize::from(cursor + 1 < total || more > 0);
    let count = share.saturating_sub(1 + below).max(1);
    (cursor + 1 - count, count)
}

fn gutter(mark: &str, parts: &[Part]) -> Vec<Part> {
    let mut row = vec![Part::Plain(mark.to_string())];
    row.extend(parts.iter().cloned());
    row
}

/// `text` cut to `width` columns, then padded to them.
fn padded(text: &str, width: usize) -> String {
    let kept = plain(&cut(&[Part::Plain(text.to_string())], width as i64));
    let pad = width.saturating_sub(text_width(&kept));
    format!("{kept}{}", " ".repeat(pad))
}

/// The widest of `names`, at most `NAME_COLUMNS`.
fn name_width<'a>(names: impl Iterator<Item = &'a str>) -> usize {
    names.map(text_width).max().unwrap_or(0).min(NAME_COLUMNS)
}

/// The widest a thread or PR name column grows.
const NAME_COLUMNS: usize = 28;

fn age_part(topic: &Topic) -> Option<Part> {
    topic
        .age
        .as_ref()
        .map(|age| tone(Tone::Dim, format!(" {age}")))
}

/// The milliseconds an age like `4m`, `3h` or `1d` stands for; `<1m` is 0.
fn age_ms(age: &str) -> Option<i64> {
    if age == "<1m" {
        return Some(0);
    }
    let unit = match age.chars().last()? {
        'm' => 60_000,
        'h' => 3_600_000,
        'd' => 86_400_000,
        _ => return None,
    };
    age[..age.len() - 1]
        .parse::<i64>()
        .ok()
        .map(|count| count * unit)
}

/// What waits on you, the items without an age first, then the longest
/// waiting: the name carries the row, the panel title carries the alert and
/// the header the count.
fn you_panel(snapshot: &Snapshot, list: &[Topic]) -> Panel {
    let mut needs: Vec<&Topic> = list
        .iter()
        .filter(|topic| topic.stage == Stage::Needs)
        .collect();
    needs.sort_by_key(|topic| topic.age.as_deref().and_then(age_ms).map(Reverse));
    let rows: Vec<Row> = needs
        .into_iter()
        .map(|topic| {
            let mut row = vec![
                tone(Tone::Bold, topic.name.clone()),
                Part::Plain(format!(" · {}", topic.fact)),
            ];
            row.extend(age_part(topic));
            row.extend(progress_parts(snapshot, topic));
            Row::new(row)
        })
        .collect();
    let more = hidden_needs(snapshot);
    Panel {
        accent: if rows.is_empty() && more == 0 {
            Tone::Bold
        } else {
            Tone::Alert
        },
        rows,
        more,
        ..Panel::new("You")
    }
}

/// One row before `grouped`: its group, its label, the rest and its PR.
type Grouped<K> = (K, Part, Vec<Part>, Option<String>);

/// Blanks a label that repeats the one on the row above, so a run of rows
/// under the same label reads as one group.
fn grouped<K: PartialEq>(rows: Vec<Grouped<K>>, width: usize) -> Vec<Row> {
    let mut last: Option<K> = None;
    rows.into_iter()
        .map(|(key, label, rest, url)| {
            let first = last.as_ref() != Some(&key);
            last = Some(key);
            let row = |label: Part| {
                let pad = width.saturating_sub(text_width(label.text()));
                let mut row = vec![label, Part::Plain(" ".repeat(pad))];
                row.extend(rest.iter().cloned());
                row
            };
            if first {
                Row {
                    url,
                    ..Row::new(row(label))
                }
            } else {
                Row {
                    labeled: Some(row(label)),
                    url,
                    ..Row::new(row(Part::Plain(String::new())))
                }
            }
        })
        .collect()
}

fn stage_tone(stage: Stage) -> Tone {
    match stage {
        Stage::Needs | Stage::Failed => Tone::Red,
        Stage::Checks | Stage::Review => Tone::Yellow,
        Stage::Done => Tone::Green,
        Stage::Triage | Stage::Progress => Tone::Cyan,
    }
}

/// The visited steps, oldest first: `Progress > Checks > Review`.
fn trail(progress: &ThreadProgress) -> Option<String> {
    let steps: Vec<String> = progress
        .visits
        .iter()
        .map(|visit| {
            let mut chars = visit.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        })
        .collect();
    (!steps.is_empty()).then(|| steps.join(" > "))
}

/// `~62 % · ~15:10`, or `~88 % · late` once the current step passed its
/// median. The time is the snapshot's `at` plus the remaining time, rounded
/// up to the minute, with the day when it is not the snapshot's local day.
fn estimate_text(snapshot: &Snapshot, estimate: &StepEstimate) -> Option<String> {
    if estimate.late {
        return Some(format!("~{} % · late", estimate.percent));
    }
    let at = parse_ms(&snapshot.at)?;
    let end = (at + estimate.remaining_ms.max(0) + 59_999).div_euclid(60_000) * 60_000;
    let zone = TimeZone::get(&snapshot.timezone).unwrap_or(TimeZone::UTC);
    let local = |ms: i64| {
        Timestamp::from_millisecond(ms)
            .ok()
            .map(|timestamp| timestamp.to_zoned(zone.clone()).date())
    };
    let clock = clock(&snapshot.timezone);
    let time = if local(end)? == local(at)? {
        clock.at_ms(end)
    } else {
        clock.day(&Timestamp::from_millisecond(end).ok()?.to_string())
    };
    Some(format!("~{} % · ~{time}", estimate.percent))
}

/// The estimate of a topic that is exactly one thread, unless the topic
/// needs you, then its steps: the estimate comes first, so a long trail is
/// what the panel cuts on a narrow row.
fn progress_parts(snapshot: &Snapshot, topic: &Topic) -> Vec<Part> {
    let [member] = topic.members.as_slice() else {
        return Vec::new();
    };
    let Some(progress) = &member.thread.progress else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    if topic.stage != Stage::Needs
        && let Some(text) = progress
            .estimate
            .as_ref()
            .and_then(|estimate| estimate_text(snapshot, estimate))
    {
        parts.push(Part::Plain(format!(" {text}")));
    }
    if let Some(trail) = trail(progress) {
        parts.push(tone(Tone::Dim, format!(" {trail}")));
    }
    parts
}

/// The PR a thread opens.
fn pr_url(thread: &BoardThread) -> Option<String> {
    thread.pr.as_ref().and_then(|pr| pr.url.clone())
}

/// The work in flight, grouped by stage with the stage named once, the
/// thread names in one column. A thread that needs you is in You only, with
/// its steps.
fn thread_topics(list: &[Topic], live: bool) -> Vec<&Topic> {
    list.iter()
        .filter(|topic| topic.is_work() && (live || topic.stage != Stage::Needs))
        .collect()
}

fn threads_panel(snapshot: &Snapshot, work: &[&Topic]) -> Panel {
    let label = work
        .iter()
        .map(|topic| text_width(topic.stage.title()))
        .max()
        .unwrap_or(0);
    let names = name_width(work.iter().map(|topic| topic.name.as_str()));
    let rows = work
        .iter()
        .map(|topic| {
            let mut rest = vec![Part::Plain(format!(
                " {}  {}",
                padded(&topic.name, names),
                topic.fact
            ))];
            rest.extend(age_part(topic));
            rest.extend(progress_parts(snapshot, topic));
            (
                topic.stage,
                tone(stage_tone(topic.stage), topic.stage.title()),
                rest,
                topic
                    .members
                    .iter()
                    .find_map(|member| pr_url(&member.thread)),
            )
        })
        .collect();
    Panel {
        counted: true,
        rows: grouped(rows, label),
        more: left_out(snapshot),
        ..Panel::new("Threads")
    }
}

/// The work items the snapshot itself left out of its lists.
fn left_out(snapshot: &Snapshot) -> usize {
    snapshot.threads.more
        + snapshot.needs_you.kept.more
        + snapshot.recent.more
        + snapshot.tickets.more
}

/// The owner's open PRs by next action, in the daemon's group order, the
/// group named once: `repo#N`, the fact in the group's tone, the title.
/// The label and name columns fit a frame `width` columns wide, the PR
/// number kept.
fn prs_panel(snapshot: &Snapshot, now: i64, width: usize) -> Panel {
    let mut panel = Panel::new("PRs");
    let prs = match &snapshot.prs {
        None => {
            panel.none = "PRs need a newer daemon";
            return panel;
        }
        Some(None) => {
            panel.none = "no PR read yet";
            return panel;
        }
        Some(Some(prs)) => prs,
    };
    panel
        .tail
        .push(tone(Tone::Dim, format!(" {}", pr_counts(prs))));
    for note in pr_notes(snapshot, prs, now) {
        panel.tail.push(tone(Tone::Yellow, format!(" · {note}")));
    }
    let items: Vec<(&PrGroup, &PrRow)> = prs
        .groups
        .iter()
        .flat_map(|group| group.items.iter().map(move |row| (group, row)))
        .collect();
    // The frame's borders and the cursor gutter take 6 columns; the label
    // gets a third of the rest at most, only the groups with a row counted.
    let inner = width.saturating_sub(6);
    let label = name_width(
        prs.groups
            .iter()
            .filter(|group| !group.items.is_empty())
            .map(|group| group.title.as_str()),
    )
    .min(inner / 3);
    let name_room = inner.saturating_sub(label + 1).min(NAME_COLUMNS);
    let names: Vec<String> = items
        .iter()
        .map(|(_, row)| {
            // A long repo is cut, never the number that tells PRs apart.
            let number = format!("#{}", row.number);
            let room = name_room.saturating_sub(text_width(&number));
            let repo = plain(&cut(&[Part::Plain(clean(&row.repo))], room as i64));
            format!("{repo}{number}")
        })
        .collect();
    let facts: Vec<String> = items
        .iter()
        .map(|(group, row)| pr_fact(group, row, now))
        .collect();
    let name = names.iter().map(|name| text_width(name)).max().unwrap_or(0);
    let fact = facts
        .iter()
        .map(|fact| text_width(fact))
        .max()
        .unwrap_or(0)
        .min(FACT_COLUMNS);
    let rows = items
        .iter()
        .zip(names.iter().zip(&facts))
        .map(|((group, row), (title, said))| {
            let shade = pr_tone(&group.key);
            (
                group.key.as_str(),
                tone(shade, padded(&clean(&group.title), label).trim_end()),
                vec![
                    Part::Plain(format!(" {}  ", padded(title, name))),
                    tone(shade, padded(said, fact)),
                    Part::Plain(format!("  {}", clean(&row.title))),
                ],
                Some(row.url.clone()),
            )
        })
        .collect();
    panel.rows = grouped(rows, label);
    panel
}

/// The widest a PR fact column grows.
const FACT_COLUMNS: usize = 48;

/// The kinds of loop rows, in the order the panel groups them: CI first,
/// since a failure there is what most often needs a look.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Loop {
    Ci,
    Relay,
    Wake,
    Incident,
}

impl Loop {
    fn label(self) -> &'static str {
        match self {
            Self::Ci => "ci",
            Self::Relay => "relay",
            Self::Wake => "wake",
            Self::Incident => "incident",
        }
    }
}

/// A loop row: its kind, its thread, what follows the name, and its PR.
struct LoopRow {
    kind: Loop,
    name: String,
    rest: Vec<Part>,
    url: Option<String>,
}

impl LoopRow {
    /// ` name rest`, the name padded to `names` columns.
    fn parts(&self, names: usize) -> Vec<Part> {
        let mut row = vec![Part::Plain(format!(" {} ", padded(&self.name, names)))];
        row.extend(self.rest.iter().cloned());
        row
    }

    /// Whether the row carries a red state word: a failed CI.
    fn failed(&self) -> bool {
        failed(&self.rest)
    }
}

/// Per thread: its relay, its CI state, its latest recovery incident, its
/// next wake. Only the state word carries a color.
fn loop_rows(thread: &BoardThread, timezone: &str) -> Vec<LoopRow> {
    let name = thread_name(thread);
    let url = pr_url(thread);
    let mut rows = Vec::new();
    // An incident may be on an older PR of the thread: it opens the current
    // PR only when it is that PR, else nothing.
    let incident_url = thread
        .ci_history
        .first()
        .and_then(|incident| url.clone().filter(|url| same_pr(url, &incident.pr)));
    let mut push = |kind, rest| {
        let url = if kind == Loop::Incident {
            incident_url.clone()
        } else {
            url.clone()
        };
        rows.push(LoopRow {
            kind,
            name: name.clone(),
            rest,
            url,
        });
    };
    if let Some(relay) = &thread.relay {
        let counted = matches!(
            relay.phase.as_str(),
            "planning" | "judging" | "amending" | "asking"
        );
        let runs = if counted {
            format!(" {}/{}", relay.runs, relay.run_cap)
        } else {
            String::new()
        };
        push(
            Loop::Relay,
            vec![tone(Tone::Cyan, clean(&relay.phase)), Part::Plain(runs)],
        );
    }
    if let Some(checks) = &thread.checks {
        let shade = if checks == "failed" {
            Tone::Red
        } else {
            Tone::Yellow
        };
        push(Loop::Ci, vec![tone(shade, clean(checks))]);
    }
    if let Some(incident) = thread.ci_history.first() {
        push(
            Loop::Incident,
            vec![
                Part::Plain(format!("{} failed", clean(&incident.pr))),
                tone(
                    Tone::Dim,
                    format!(" {}", clock(timezone).at(&incident.failed_at)),
                ),
            ],
        );
    }
    if let Some(wake) = &thread.wake {
        push(Loop::Wake, vec![Part::Plain(clean(wake))]);
    }
    rows
}

/// Whether a `https://github.com/owner/repo/pull/N` URL is the PR `key`
/// names as `owner/repo#N`.
fn same_pr(url: &str, key: &str) -> bool {
    url.strip_prefix("https://github.com/")
        .and_then(|path| path.split_once("/pull/"))
        .is_some_and(|(repo, number)| key == format!("{repo}#{number}"))
}

/// The loops of every listed thread, once per thread.
fn loop_list(snapshot: &Snapshot) -> Vec<LoopRow> {
    let mut seen = std::collections::HashSet::new();
    snapshot
        .threads
        .items
        .iter()
        .chain(&snapshot.recent.items)
        .chain(&snapshot.needs_you.kept.items)
        .filter(|thread| seen.insert(thread.id.as_str()))
        .flat_map(|thread| loop_rows(thread, &snapshot.timezone))
        .collect()
}

/// Whether parts carry a red state word: a failed CI.
fn failed(parts: &[Part]) -> bool {
    parts
        .iter()
        .any(|part| matches!(part, Part::Tone(Tone::Red, _)))
}

/// The loops grouped by kind, CI failures first in their group, the kind
/// named once per group, the thread names in one column.
fn loops_panel(snapshot: &Snapshot) -> Panel {
    let mut rows = loop_list(snapshot);
    rows.sort_by_key(|row| (row.kind, !row.failed()));
    let names = name_width(rows.iter().map(|row| row.name.as_str()));
    let label = Loop::Incident.label().len();
    Panel {
        rows: grouped(
            rows.into_iter()
                .map(|row| {
                    (
                        row.kind,
                        tone(Tone::Dim, row.kind.label()),
                        row.parts(names),
                        row.url,
                    )
                })
                .collect(),
            label,
        ),
        ..Panel::new("Loops")
    }
}

fn stage_word(stage: Stage) -> &'static str {
    match stage {
        Stage::Needs => "need you",
        Stage::Triage => "triage",
        Stage::Progress => "in progress",
        Stage::Checks => "in checks",
        Stage::Review => "in review",
        Stage::Done => "done",
        Stage::Failed => "failed",
    }
}

/// One row counting the work in flight per stage, `5 in progress · 2 in
/// review`: the Threads tab holds the list.
fn summary_panel(snapshot: &Snapshot, list: &[Topic]) -> Panel {
    let mut row: Vec<Part> = Vec::new();
    for stage in Stage::ALL
        .into_iter()
        .filter(|stage| *stage != Stage::Needs)
    {
        let count = list
            .iter()
            .filter(|topic| topic.is_work() && topic.stage == stage)
            .count();
        if count == 0 {
            continue;
        }
        if !row.is_empty() {
            row.push(tone(Tone::Dim, " · "));
        }
        row.push(tone(Tone::Bold, count.to_string()));
        row.push(Part::Plain(" ".to_string()));
        row.push(tone(stage_tone(stage), stage_word(stage)));
    }
    let left_out = left_out(snapshot);
    if !row.is_empty() && left_out > 0 {
        row.push(tone(Tone::Dim, format!(" · +{left_out} not listed")));
    }
    Panel {
        rows: if row.is_empty() {
            Vec::new()
        } else {
            vec![Row::new(row)]
        },
        ..Panel::new("Threads")
    }
}

/// What fails without asking you: the stopped or failed threads, then the
/// red CI runs. `none` when all is well.
fn failing_panel(snapshot: &Snapshot, list: &[Topic]) -> Panel {
    let mut rows: Vec<Grouped<u8>> = list
        .iter()
        .filter(|topic| topic.is_work() && topic.stage == Stage::Failed)
        .map(|topic| {
            let mut rest = vec![Part::Plain(format!(" {} · {}", topic.name, topic.fact))];
            rest.extend(age_part(topic));
            (0, tone(Tone::Dim, "thread"), rest, None)
        })
        .collect();
    rows.extend(
        loop_list(snapshot)
            .into_iter()
            .filter(|row| row.kind == Loop::Ci && row.failed())
            .map(|row| {
                let mut rest = vec![Part::Plain(format!(" {} ", row.name))];
                rest.extend(row.rest);
                (1, tone(Tone::Dim, row.kind.label()), rest, None)
            }),
    );
    Panel {
        accent: if rows.is_empty() {
            Tone::Bold
        } else {
            Tone::Red
        },
        counted: !rows.is_empty(),
        rows: grouped(rows, "thread".len()),
        ..Panel::new("Failing")
    }
}

/// Shares `room` content rows between panels, one row at a time to each
/// panel that still wants one, so every panel gets a row before any gets two.
fn shares(panels: &[&Panel], room: Option<usize>) -> Vec<usize> {
    shares_of(panels.iter().map(|panel| panel.wanted()).collect(), room)
}

/// Rows given to each of `wanted`, one at a time in turn, within `room`.
fn shares_of(wanted: Vec<usize>, room: Option<usize>) -> Vec<usize> {
    let Some(mut room) = room else {
        return wanted;
    };
    let mut given = vec![0; wanted.len()];
    while room > 0 {
        let mut gave = false;
        for (index, want) in wanted.iter().enumerate() {
            if room > 0 && given[index] < *want {
                given[index] += 1;
                room -= 1;
                gave = true;
            }
        }
        if !gave {
            break;
        }
    }
    given
}

/// The content rows of each panel in `room` lines, titles included; with
/// `last_first` the last panel takes up to two rows (a row and its
/// `+N more`) before the others share the rest.
fn given(panels: &[&Panel], room: Option<usize>, last_first: bool) -> Vec<usize> {
    let room = room.map(|rows| rows.saturating_sub(panels.len()));
    let Some((last, rest)) = panels.split_last().filter(|_| last_first) else {
        return shares(panels, room);
    };
    let head = room.map_or(0, |room| last.wanted().min(2).min(room));
    let wanted = std::iter::once(last.wanted() - head)
        .chain(rest.iter().map(|panel| panel.wanted()))
        .collect();
    let mut given = shares_of(wanted, room.map(|room| room - head));
    given[0] += head;
    given.rotate_left(1);
    given
}

/// A column of panels in `room` lines (`None`: all rows). A panel left
/// without a content row is not drawn, and its title row goes to the others.
fn column_of(panels: &[&Panel], room: Option<usize>, last_first: bool) -> Vec<Line> {
    let mut kept = panels.to_vec();
    loop {
        let shares = given(&kept, room, last_first);
        match shares.iter().position(|share| *share == 0) {
            Some(empty) if room.is_some() && kept.len() > 1 => {
                kept.remove(empty);
            }
            _ => {
                return shares
                    .into_iter()
                    .zip(&kept)
                    .flat_map(|(share, panel)| panel.lines(share, None))
                    .collect();
            }
        }
    }
}

fn column(panels: &[&Panel], room: Option<usize>) -> Vec<Line> {
    column_of(panels, room, false)
}

/// `column`, but the last panel takes up to two rows (a row and its
/// `+N more`) before the others share the rest.
fn column_last_first(panels: &[&Panel], room: Option<usize>) -> Vec<Line> {
    column_of(panels, room, true)
}

fn pad(parts: &[Part], width: usize) -> Vec<Part> {
    let mut row = clip(parts, width as i64);
    let used = text_width(&plain(&row));
    row.push(Part::Plain(" ".repeat(width.saturating_sub(used))));
    row
}

/// The two widths of a two-column layout, a space between them.
fn halves(width: usize) -> (usize, usize) {
    let left = (width - 1) / 2;
    (left, width - 1 - left)
}

/// Two columns side by side, the left one padded to its width.
fn beside(
    left: &[Vec<Part>],
    right: &[Vec<Part>],
    (left_width, right_width): (usize, usize),
) -> Vec<Vec<Part>> {
    (0..left.len().max(right.len()))
        .map(|index| {
            let mut row = pad(left.get(index).map_or(&[][..], Vec::as_slice), left_width);
            row.push(Part::Plain(" ".to_string()));
            row.extend(clip(
                right.get(index).map_or(&[][..], Vec::as_slice),
                right_width as i64,
            ));
            row
        })
        .collect()
}

fn too_small(look: &Look, width: usize) -> Option<Vec<Vec<Part>>> {
    let rows = look.rows?;
    (width < MIN_COLUMNS || rows < MIN_ROWS).then(|| {
        vec![shown(
            &[tone(
                Tone::Yellow,
                format!("too small: {width}x{rows}, needs {MIN_COLUMNS}x{MIN_ROWS}"),
            )],
            width as i64,
        )]
    })
}

/// Why the last fetch failed, as its line says it.
fn trouble(look: &Look) -> Option<String> {
    let retry = if look.rows.is_some() {
        ", retrying"
    } else {
        ""
    };
    look.problem.map(|problem| match problem {
        Problem::Down(cause) => format!("fleet daemon down: {cause}{retry}"),
        Problem::Failed(cause) => format!("fleet control: {cause}{retry}"),
    })
}

fn waiting(look: &Look) -> Vec<Line> {
    look.problem
        .is_none()
        .then(|| Line::Body(vec![tone(Tone::Dim, "waiting for the first snapshot")]))
        .into_iter()
        .collect()
}

fn head(look: &Look, all: Option<&Topics>, width: usize) -> Vec<Part> {
    let needs = look
        .snapshot
        .zip(all)
        .map(|(snapshot, all)| need_count(snapshot, all));
    shown(&header(look, needs, width), width as i64)
}

/// On a screen, cuts or pads the rows to the body's height; then the
/// trouble line and the footer.
fn closed(
    mut out: Vec<Vec<Part>>,
    look: &Look,
    trouble: Option<String>,
    footer: Vec<Part>,
) -> Vec<Vec<Part>> {
    let width = look.width.max(1);
    if let Some(rows) = look.rows {
        let body = rows.saturating_sub(1 + usize::from(trouble.is_some()));
        out.truncate(body);
        out.resize(body, Vec::new());
    }
    if let Some(trouble) = trouble {
        out.push(shown(&[tone(Tone::Red, clean(&trouble))], width as i64));
    }
    if look.rows.is_some() {
        out.push(shown(&footer, width as i64));
    }
    out
}

/// The rows of the whole cockpit for `look`, every panel on one picture
/// (`--once`): from 100 columns You and Loops on the left, Threads and
/// Activity on the right.
pub fn control_picture(look: &Look) -> Vec<Vec<Part>> {
    let width = look.width.max(1);
    if let Some(small) = too_small(look, width) {
        return small;
    }
    let all = look.snapshot.map(topics);
    let trouble = trouble(look);
    let room = look
        .rows
        .map(|rows| rows.saturating_sub(2 + usize::from(trouble.is_some())));
    let mut out = vec![head(look, all.as_ref(), width)];
    if let (Some(snapshot), Some(all)) = (look.snapshot, all.as_ref()) {
        let you = you_panel(snapshot, &all.list);
        let threads = threads_panel(snapshot, &thread_topics(&all.list, false));
        let loops = loops_panel(snapshot);
        let activity = look
            .activity
            .map(|activity| activity_panel(activity, look.now));
        if width >= WIDE_COLUMNS {
            let mut right = vec![&threads];
            right.extend(activity.as_ref());
            let (left_width, right_width) = halves(width);
            out.extend(beside(
                &flat(column(&[&you, &loops], room), left_width),
                &flat(column(&right, room), right_width),
                (left_width, right_width),
            ));
        } else {
            let mut stacked = vec![&you, &threads, &loops];
            stacked.extend(activity.as_ref());
            out.extend(flat(column(&stacked, room), width));
        }
    } else {
        out.extend(flat(waiting(look), width));
    }
    closed(out, look, trouble, vec![tone(Tone::Dim, FOOTER)])
}

fn activity_panel(activity: &Activity, now: i64) -> Panel {
    let (title, rows) = activity.view(now);
    Panel {
        rows: rows.into_iter().map(Row::new).collect(),
        ..Panel::new(&title)
    }
}

/// What a tab's name carries on the bar: a count, red when it alerts.
#[derive(Clone, Copy, Default)]
struct Tally {
    count: Option<usize>,
    alert: bool,
}

/// `[1 Overview]  2 Threads 12  3 PRs 4  4 Loops 7  5 Activity  6 Log`: the
/// open tab in brackets and the accent, the others dim, a count red while it
/// alerts, on the open tab too.
fn tab_bar(open: Tab, tallies: &[Tally; 6], width: usize) -> Vec<Part> {
    let line = tab_line(open, tallies, false);
    if text_width(&plain(&line)) <= width {
        return line;
    }
    tab_line(open, tallies, true)
}

/// The tab bar; `compact` names only the open tab and drops the counts.
fn tab_line(open: Tab, tallies: &[Tally; 6], compact: bool) -> Vec<Part> {
    let mut line = Vec::new();
    for tab in Tab::ALL {
        let tally = tallies[tab.index()];
        if !line.is_empty() {
            line.push(Part::Plain("  ".to_string()));
        }
        let label = if compact && tab != open {
            (tab.index() + 1).to_string()
        } else {
            format!("{} {}", tab.index() + 1, tab.title())
        };
        let count = tally
            .count
            .filter(|_| !compact)
            .map(|count| format!(" {count}"))
            .unwrap_or_default();
        let (name, shade) = if tab == open {
            (Tone::Primary, Tone::Primary)
        } else {
            (Tone::Dim, Tone::Dim)
        };
        let shade = if tally.alert { Tone::Red } else { shade };
        if tab == open {
            line.push(tone(name, format!("[{label}")));
        } else {
            line.push(tone(name, label));
        }
        if !count.is_empty() {
            line.push(tone(shade, count));
        }
        if tab == open {
            line.push(tone(name, "]"));
        }
    }
    line
}

/// The keys of the open tab, each key in the accent and its word dim, after
/// the notice of the last action.
fn footer(
    tab: Tab,
    notice: Option<&str>,
    inspecting: bool,
    selection: Option<&Selection>,
) -> Vec<Part> {
    let mut keys = vec![("1-6", "tabs")];
    if inspecting {
        keys = vec![("esc", "threads")];
        if selection.is_some_and(|thread| thread.members.len() > 1) {
            keys.push(("[/]", "member"));
        }
        if selection.is_some_and(|thread| thread.question.is_some()) {
            keys.push(("a", "answer question"));
        }
        if selection.is_some_and(|thread| thread.url.is_some()) {
            keys.push(("o", "open PR"));
        }
    } else if tab == Tab::Threads {
        keys.extend([("j/k", "move"), ("enter", "inspect"), ("o", "open PR")]);
    } else {
        if tab.listed() {
            keys.extend([("j/k", "move"), ("o", "open PR")]);
        }
        keys.push(("enter", "decide"));
    }
    keys.extend([("i", "inbox"), ("r", "refresh"), ("q", "quit")]);
    let mut line = vec![Part::Plain(" ".to_string())];
    if let Some(notice) = notice {
        line.push(tone(Tone::Cyan, clean(notice)));
        line.push(Part::Plain("  ".to_string()));
    }
    for (index, (key, word)) in keys.into_iter().enumerate() {
        if index > 0 {
            line.push(tone(Tone::Dim, " · "));
        }
        line.push(tone(Tone::Primary, key));
        line.push(tone(Tone::Dim, format!(" {word}")));
    }
    line
}

/// The least the Journal is drawn with: its title, the line counting the
/// events left out, and the newest event.
const JOURNAL_FLOOR: usize = 3;

/// You, the stage counts and what fails, then the newest Journal events
/// below, a third of the room at least. `room` counts the lines inside the
/// frame, its top border included, `height` the frame with its bottom one.
fn overview(
    look: &Look,
    lists: Option<(&Snapshot, &[Topic])>,
    journal: Option<&Journal>,
    room: Option<usize>,
    width: usize,
) -> Vec<Vec<Part>> {
    let wide = width >= WIDE_COLUMNS;
    let height = room.map(|room| room + 1);
    let panels = lists.map(|(snapshot, list)| {
        (
            you_panel(snapshot, list),
            summary_panel(snapshot, list),
            failing_panel(snapshot, list),
        )
    });
    // Each panel keeps its title and a row, and Failing one failure and its
    // `+N more`, given before the others; the Journal takes what is left, up to its
    // share, and is dropped, its rows given back, below `JOURNAL_FLOOR`. On a
    // wide screen the Journal has a frame of its own, one bottom border more.
    let border = usize::from(wide);
    let floor = panels.as_ref().map_or(0, |(_, _, failing)| {
        let failing = 1 + failing.wanted().min(2);
        if wide { 2 + failing } else { 4 + failing }
    });
    let reserve = journal.zip(room).map_or(0, |(journal, room)| {
        journal
            .wanted()
            .min((room / 3).max(4))
            .min(room.saturating_sub(floor + border))
    });
    let journal =
        journal.filter(|journal| room.is_none() || reserve >= journal.wanted().min(JOURNAL_FLOOR));
    let reserve = if journal.is_some() {
        reserve + border
    } else {
        0
    };
    let panels_room = room.map(|room| room.saturating_sub(reserve));
    if !wide {
        let mut lines = match &panels {
            Some((you, summary, failing)) => {
                column_last_first(&[you, summary, failing], panels_room)
            }
            None => waiting(look),
        };
        if let Some(journal) = journal {
            if let Some(cut) = panels_room {
                lines.truncate(cut);
            }
            let content = room.map(|room| room.saturating_sub(lines.len() + 1));
            lines.extend(journal.lines(look.snapshot, content));
        }
        return framed(lines, width, height);
    }
    let (left_width, right_width) = halves(width);
    let (mut left, mut right) = match &panels {
        Some((you, summary, failing)) => (
            column(&[you], panels_room),
            column_last_first(&[summary, failing], panels_room),
        ),
        None => (waiting(look), Vec::new()),
    };
    let Some(journal) = journal else {
        return beside(
            &framed(left, left_width, height),
            &framed(right, right_width, height),
            (left_width, right_width),
        );
    };
    if let Some(cut) = panels_room {
        left.truncate(cut);
        right.truncate(cut);
    }
    // A frame draws its bottom border, and its top one too unless the first
    // line is a title that sits in it.
    let tall = |lines: &[Line]| {
        lines.len() + 1 + usize::from(!matches!(lines.first(), Some(Line::Title(_))))
    };
    let top = tall(&left).max(tall(&right));
    let mut out = beside(
        &framed(left, left_width, Some(top)),
        &framed(right, right_width, Some(top)),
        (left_width, right_width),
    );
    let rest = height.map(|height| height.saturating_sub(top));
    let content = rest.map(|rest| rest.saturating_sub(2));
    out.extend(framed(journal.lines(look.snapshot, content), width, rest));
    out
}

/// The 24 h series, then the Journal in the rest of the room.
fn activity_view(look: &Look, journal: Option<&Journal>, room: Option<usize>) -> Vec<Line> {
    let series_room = room.map(|room| {
        room.saturating_sub(journal.map_or(0, |journal| journal.wanted().min(JOURNAL_FLOOR)))
    });
    let mut out = look.activity.map_or_else(Vec::new, |activity| {
        column(&[&activity_panel(activity, look.now)], series_room)
    });
    if let Some(journal) = journal {
        let content = room.map(|room| room.saturating_sub(out.len() + 1));
        out.extend(journal.lines(look.snapshot, content));
    }
    out
}

/// What the live cockpit shows besides the snapshot: the open tab, its
/// cursor and the notice of the last action.
pub struct View<'a> {
    pub tab: Tab,
    /// The selected row of a list tab, clamped to the list on draw.
    pub cursor: usize,
    pub notice: Option<&'a str>,
}

/// A drawn cockpit: its rows, the cursor as drawn on a list tab, and the PR
/// the selected row opens.
pub struct Picture {
    pub rows: Vec<Vec<Part>>,
    /// Whether the first row is the header and the last the footer.
    pub bars: bool,
    pub cursor: Option<usize>,
    pub target: Option<String>,
    pub(super) thread: Option<Selection>,
}

/// The rows of the live cockpit on `view.tab`: the header, the tab bar, the
/// view in a frame that fills the screen, then the trouble line and the
/// footer. `log` gives the last lines of the daemon log that fit the room it
/// is handed.
pub fn control_screen(
    look: &Look,
    view: &View,
    journal: Option<&Journal>,
    log: &dyn Fn(usize) -> Vec<String>,
) -> Picture {
    live_screen(look, view, journal, log, None, false)
}

pub(super) fn live_screen(
    look: &Look,
    view: &View,
    journal: Option<&Journal>,
    log: &dyn Fn(usize) -> Vec<String>,
    selected: Option<&Selection>,
    inspecting: bool,
) -> Picture {
    let width = look.width.max(1);
    let tab = view.tab;
    let short_footer = || footer(tab, view.notice, inspecting, selected);
    let picture = |rows| Picture {
        rows,
        bars: false,
        cursor: None,
        target: None,
        thread: None,
    };
    if let Some(small) = too_small(look, width) {
        // The log stays readable below the cockpit's minimum size: its last
        // lines alone, then the footer.
        if tab != Tab::Log {
            return picture(small);
        }
        let rows = look.rows.unwrap_or(1);
        let mut out: Vec<Vec<Part>> = log(rows.saturating_sub(1))
            .into_iter()
            .map(|line| shown(&[Part::Plain(line)], width as i64))
            .collect();
        out.truncate(rows.saturating_sub(1));
        out.resize(rows.saturating_sub(1), Vec::new());
        out.push(shown(&short_footer(), width as i64));
        return picture(out);
    }
    let all = look.snapshot.map(topics);
    let trouble = trouble(look);
    let room = look
        .rows
        .map(|rows| rows.saturating_sub(4 + usize::from(trouble.is_some())));
    let height = room.map(|room| room + 1);
    let lists = look
        .snapshot
        .zip(all.as_ref())
        .map(|(snapshot, all)| (snapshot, all.list.as_slice()));
    let work = lists.map(|(_, list)| thread_topics(list, true));
    let threads = lists
        .zip(work.as_ref())
        .map(|((snapshot, _), work)| threads_panel(snapshot, work));
    let prs = look
        .snapshot
        .map(|snapshot| prs_panel(snapshot, look.now, width));
    let loops = look.snapshot.map(loops_panel);
    let mut tallies = [Tally::default(); 6];
    tallies[Tab::Threads.index()].count =
        threads.as_ref().map(|panel| panel.rows.len() + panel.more);
    if let Some(Some(Some(overview))) = look.snapshot.map(|snapshot| snapshot.prs.as_ref()) {
        tallies[Tab::Prs.index()] = Tally {
            count: usize::try_from(overview.total).ok(),
            alert: overview.for_you > 0,
        };
    }
    tallies[Tab::Loops.index()] = Tally {
        count: loops.as_ref().map(|panel| panel.rows.len()),
        alert: loops
            .as_ref()
            .is_some_and(|panel| panel.rows.iter().any(|row| failed(&row.parts))),
    };
    let mut bar = vec![Part::Plain(" ".to_string())];
    bar.extend(head(look, all.as_ref(), width.saturating_sub(1)));
    let mut tabs = vec![Part::Plain(" ".to_string())];
    tabs.extend(tab_bar(tab, &tallies, width.saturating_sub(1)));
    let mut out = vec![bar, shown(&tabs, width as i64)];
    let mut cursor = None;
    let mut target = None;
    let mut thread = None;
    let mut full_inspector = false;
    let mut list = |panel: Option<Panel>| {
        let Some(panel) = panel else {
            return framed(waiting(look), width, height);
        };
        let at = view.cursor.min(panel.rows.len().saturating_sub(1));
        cursor = Some(at);
        target = panel.rows.get(at).and_then(|row| row.url.clone());
        let share = room.map_or_else(|| panel.wanted(), |room| room.saturating_sub(1));
        framed(panel.lines(share, Some(at)), width, height)
    };
    out.extend(match tab {
        Tab::Overview => overview(look, lists, journal, room, width),
        Tab::Threads => match (look.snapshot, work.as_ref(), threads) {
            (Some(snapshot), Some(work), Some(panel)) => {
                let chosen = selected.and_then(|previous| {
                    work.iter()
                        .position(|topic| inspect::topic_key(topic) == previous.topic)
                });
                let at = chosen
                    .unwrap_or(view.cursor)
                    .min(work.len().saturating_sub(1));
                cursor = Some(at);
                target = panel.rows.get(at).and_then(|row| row.url.clone());
                let share = room.map_or_else(|| panel.wanted(), |room| room.saturating_sub(1));
                let draw_list = |width| framed(panel.lines(share, Some(at)), width, height);
                let details = work.get(at).and_then(|topic| {
                    let preferred = selected
                        .filter(|_| chosen.is_some())
                        .map(Selection::member_id);
                    let selection = inspect::Selection::for_topic(snapshot, topic, preferred)?;
                    full_inspector = inspecting && chosen.is_some();
                    if full_inspector {
                        target = selection.url.clone();
                    }
                    let details = (full_inspector || width >= WIDE_COLUMNS).then(|| {
                        inspect::lines(
                            snapshot,
                            topic,
                            &selection,
                            journal,
                            room.unwrap_or(usize::MAX),
                        )
                    });
                    thread = Some(selection);
                    details
                });
                match details {
                    Some(details) if full_inspector => framed(details, width, height),
                    Some(details) if width >= WIDE_COLUMNS => {
                        let left = width / 3;
                        let right = width - left - 1;
                        beside(
                            &draw_list(left),
                            &framed(details, right, height),
                            (left, right),
                        )
                    }
                    _ => draw_list(width),
                }
            }
            _ => framed(waiting(look), width, height),
        },
        Tab::Prs => list(prs),
        Tab::Loops => list(loops),
        Tab::Activity => framed(activity_view(look, journal, room), width, height),
        Tab::Log => {
            let mut lines = vec![Line::Title(vec![tone(Tone::Bold, "daemon log")])];
            lines.extend(
                log(room.map_or(usize::MAX, |room| room.saturating_sub(1)))
                    .into_iter()
                    .map(|line| Line::Body(vec![Part::Plain(line)])),
            );
            framed(lines, width, height)
        }
    });
    Picture {
        rows: closed(
            out,
            look,
            trouble,
            footer(tab, view.notice, full_inspector, thread.as_ref()),
        ),
        bars: true,
        cursor,
        target,
        thread,
    }
}
