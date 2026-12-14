//! Scheduled definitions and their recorded executions. Only the selected detail opens journals.
pub(super) mod producer;
use super::asks::{record, text};
use super::board::BoardDeps;
use super::socket::{CallError, CallResult};
use crate::config::cron::{WallMinute, cron_matches, parse_cron};
use crate::config::schema::{AgentSpec, CatchUp, FleetSpec, Trigger};
use crate::schedule::{HISTORY_LIMIT, History};
use crate::sources::routines::{RoutineRow, Routines, history};
use crate::storage::db::{QuestionFrom, Storage};
use crate::time::{iso_string, now_ms};
use jiff::{
    Timestamp,
    tz::{AmbiguousOffset, TimeZone},
};
use serde_json::{Value, json};
use std::path::Path;

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

// Scan local dates then only the configured hours/minutes, including leap-day schedules.
// A skipped minute fires at the transition itself (ticks::firing_slot). A repeated minute
// has one wall-clock identity and its first passage is the scheduled occurrence.
fn next_cron(expression: &str, zone: &str, now: i64) -> Option<String> {
    let cron = parse_cron(expression)?;
    let zone = TimeZone::get(zone).ok()?;
    let local = Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned(zone.clone());
    let mut date = local.date();
    let first_hour = *cron.hours.first()?;
    let first_minute = *cron.minutes.first()?;
    for _ in 0..=366 * 8 {
        let wall = WallMinute {
            minute: first_minute,
            hour: first_hour,
            month: date.month() as u64,
            day: date.day() as u64,
            weekday: date.weekday().to_sunday_zero_offset() as u64,
        };
        if cron_matches(&cron, &wall) {
            for &hour in &cron.hours {
                for &minute in &cron.minutes {
                    let dt = date.at(hour as i8, minute as i8, 0, 0);
                    if dt <= local.datetime() {
                        continue;
                    }
                    let candidate = zone.to_ambiguous_timestamp(dt);
                    let ts = match candidate.offset() {
                        AmbiguousOffset::Gap { .. } => zone
                            .following(candidate.earlier().ok()?)
                            .next()?
                            .timestamp(),
                        _ => candidate.earlier().ok()?,
                    };
                    if ts.as_millisecond() > now {
                        return Some(iso_string(ts.as_millisecond()));
                    }
                }
            }
        }
        date = date.tomorrow().ok()?;
    }
    None
}

fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn next_recap(times: &[u16], timezone: &str, now: i64) -> Option<String> {
    let zone = TimeZone::get(timezone).ok()?;
    let mut date = Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    for _ in 0..8 {
        if (1..=5).contains(&date.weekday().to_monday_one_offset()) {
            let next = times
                .iter()
                .filter_map(|&minute| {
                    date.at((minute / 60) as i8, (minute % 60) as i8, 0, 0)
                        .to_zoned(zone.clone())
                        .ok()
                        .map(|z| z.timestamp().as_millisecond())
                })
                .filter(|&ms| ms > now)
                .min();
            if next.is_some() {
                return next.map(iso_string);
            }
        }
        date = date.tomorrow().ok()?;
    }
    None
}

enum Definition<'a> {
    Agent {
        agent: &'a AgentSpec,
        trigger: &'a str,
        cron: &'a str,
        description: Option<&'a str>,
        catch_up: CatchUp,
    },
    Routine(&'a RoutineRow, &'a Path),
    Recap(&'a [u16]),
}

impl Definition<'_> {
    fn id(&self) -> String {
        match self {
            Self::Agent { agent, trigger, .. } => format!("agent:{}:{trigger}", agent.name),
            Self::Routine(row, _) => format!("routine:{}", row.name),
            Self::Recap(_) => "recap:prs".into(),
        }
    }

    fn describe(
        &self,
        storage: &Storage,
        timezone: &str,
        now: i64,
        detail: bool,
        routine_history: Option<History>,
        paused: bool,
    ) -> CallResult<(Value, History)> {
        let limit = if detail { HISTORY_LIMIT + 1 } else { 1 };
        let (mut task, history) = match self {
            Self::Agent {
                agent,
                trigger,
                cron,
                catch_up,
                description,
            } => {
                let runs = storage.schedule_ticks(&agent.name, trigger, limit)?;
                let breaker = storage
                    .latest_question(
                        &QuestionFrom::Agent(agent.name.clone()),
                        &format!("breaker:{trigger}"),
                    )?
                    .is_some_and(|q| {
                        q.answer.as_ref().and_then(|a| a.key.as_deref()) != Some("continue")
                    });
                let state = if paused {
                    Some("paused")
                } else if breaker {
                    Some("stopped")
                } else {
                    None
                };
                (
                    json!({"source":"agent","name":trigger,"owner":agent.name,"agent":agent.name,"trigger":trigger,
                        "description":description,"cron":cron,"catchUp":catch_up.as_str(),"cadence":cron,"timezone":timezone,
                        "next": if state.is_some() {None} else {next_cron(cron,timezone,now)}, "state":state
                    }),
                    History::newest(runs),
                )
            }
            Self::Routine(row, _) => {
                let cadence = row
                    .slots
                    .iter()
                    .map(|slot| {
                        let day = slot.weekday.map_or("Daily", |i| DAYS[i as usize]);
                        format!("{day} {:02}:{:02}", slot.hour, slot.minute)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let history = routine_history
                    .unwrap_or_else(|| History::newest(history::latest(row).into_iter().collect()));
                (
                    json!({"source":"routine","name":row.name,"owner":row.source,"label":row.label,"cadence":cadence,
                    "slots":row.slots,"timezone":row.timezone,"description":row.description,"next":row.next,
                    "state":row.state,"attention":row.attention,"late":row.late,"reason":row.reason}),
                    history,
                )
            }
            Self::Recap(times) => {
                let runs = storage.schedule_recaps(limit)?;
                let times_text: Vec<_> = times.iter().copied().map(clock).collect();
                (
                    json!({"source":"recap","name":"PR recap","owner":"Fleet","times":times_text,
                    "description":"Reports pull requests ready to announce on working days.",
                    "cadence":format!("Weekdays {}",times_text.join(", ")),"timezone":timezone,
                    "next":if paused {None} else {next_recap(times,timezone,now)},"state":paused.then_some("paused")}),
                    History::newest(runs),
                )
            }
        };
        task["id"] = json!(self.id());
        let latest = history.runs.first();
        task["lastAt"] = json!(latest.map(|run| run.ended.as_ref().unwrap_or(&run.at)));
        task["lastState"] = json!(latest.map(|run| &run.state));
        if task["state"].is_null() {
            task["state"] = json!(latest.map_or("never", |run| run.state.as_str()));
        }
        if let Some(zone) = task["timezone"].as_str()
            && let Ok(clock) = crate::board::render::try_clock(zone)
        {
            if let Some(next) = task["next"].as_str() {
                task["nextLocal"] = json!(clock.day(next));
            }
            if let Some(last) = task["lastAt"].as_str() {
                task["lastLocal"] = json!(clock.day(last));
            }
        }
        Ok((task, history))
    }
}

fn definitions<'a>(
    fleet: &'a FleetSpec,
    recap_at: &'a [u16],
    routines: Option<&'a Routines>,
) -> Vec<Definition<'a>> {
    let mut tasks = Vec::new();
    for agent in &fleet.agents {
        for trigger in &agent.triggers {
            if let Trigger::Schedule {
                id,
                cron,
                catch_up,
                description,
            } = trigger
            {
                tasks.push(Definition::Agent {
                    agent,
                    trigger: id,
                    cron,
                    catch_up: *catch_up,
                    description: description.as_deref(),
                });
            }
        }
    }
    if let Some(Routines::Reading { rows, dir, .. }) = routines {
        tasks.extend(
            rows.iter()
                .map(|row| Definition::Routine(row, Path::new(dir))),
        );
    }
    if !recap_at.is_empty() {
        tasks.push(Definition::Recap(recap_at));
    }
    tasks
}

pub fn list(
    storage: &Storage,
    fleet: &FleetSpec,
    recap_at: &[u16],
    routines: Option<&Routines>,
    now: i64,
    paused: bool,
) -> CallResult<Vec<Value>> {
    definitions(fleet, recap_at, routines)
        .into_iter()
        .map(|task| {
            task.describe(storage, &fleet.timezone, now, false, None, paused)
                .map(|(row, _)| row)
        })
        .collect()
}

pub(super) async fn page(
    deps: &BoardDeps,
    dir: Option<&str>,
    params: Option<&Value>,
) -> CallResult<Value> {
    use crate::sources::routines::{
        Reading, kernel_birth, launch_agents_dir, read_page, valid_name,
    };
    let params = record(params)?;
    let after = text(&params, "after")?;
    if params.len() != 1 || !valid_name(&after) {
        return Err(CallError::range(
            "Expected the last routine name on the previous page.",
        ));
    }
    let dir = dir.ok_or_else(|| CallError::range("The routine source is unavailable."))?;
    let now = deps.now.as_ref().map_or_else(now_ms, |now| now());
    let root = dir.to_owned();
    let timezone = deps.fleet.timezone.clone();
    let page = tokio::task::spawn_blocking(move || {
        read_page(
            &Reading {
                dir: &root,
                timezone: &timezone,
                launch_agents: &launch_agents_dir(),
                births: &kernel_birth,
            },
            &[],
            now,
            &after,
        )
    })
    .await
    .map_err(|e| CallError::other(e.to_string()))?;
    match page {
        Routines::Reading { rows, more, .. } => {
            let cursor = rows.iter().map(|r| r.name.as_str()).max();
            let tasks = rows
                .iter()
                .map(|row| {
                    Definition::Routine(row, Path::new(dir))
                        .describe(&deps.storage, &deps.fleet.timezone, now, false, None, false)
                        .map(|(task, _)| task)
                })
                .collect::<CallResult<Vec<_>>>()?;
            Ok(json!({"tasks":tasks,"after":cursor,"more":more}))
        }
        Routines::Failed { error, .. } => Err(CallError::range(error)),
    }
}

fn selected_routine(
    dir: &str,
    timezone: &str,
    id: &str,
    previous: &[RoutineRow],
) -> CallResult<RoutineRow> {
    use crate::sources::routines::{Reading, kernel_birth, launch_agents_dir, selected};
    let name = id
        .strip_prefix("routine:")
        .ok_or_else(|| CallError::range("Expected a routine identity."))?;
    selected(
        &Reading {
            dir,
            timezone,
            launch_agents: &launch_agents_dir(),
            births: &kernel_birth,
        },
        name,
        previous,
        now_ms(),
    )
    .map_err(CallError::range)
}

pub(super) fn producer_for(
    dir: Option<&str>,
    id: &str,
    timezone: &str,
    home: &Path,
) -> CallResult<producer::Producer> {
    let dir =
        dir.ok_or_else(|| producer::failure("unsupported", "Configure the routine source first."))?;
    let row = selected_routine(dir, timezone, id, &[])?;
    producer::Producer::registered(
        home,
        Path::new(dir),
        &row.name,
        row.source.as_deref(),
        row.label.as_deref(),
    )
}

pub async fn show(deps: &BoardDeps, params: Option<&Value>) -> CallResult<Value> {
    show_with_previous(deps, params, Default::default()).await
}

pub(super) async fn show_with_previous(
    deps: &BoardDeps,
    params: Option<&Value>,
    last: std::sync::Arc<Vec<RoutineRow>>,
) -> CallResult<Value> {
    let params = record(params)?;
    let id = text(&params, "id")?;
    if params.len() != 1 {
        return Err(CallError::range("schedule show takes only id"));
    }
    let routines = if id.starts_with("routine:") {
        deps.routines.as_ref().and_then(|get| get())
    } else {
        None
    };
    let extra;
    let mut definitions = definitions(&deps.fleet, &deps.recap_at, None);
    let source_dir;
    if let Some(routines) = routines {
        let (dir, previous) = match routines {
            Routines::Reading { dir, rows, .. } => (dir, rows),
            Routines::Failed { dir, .. } => (dir, last.as_ref().clone()),
        };
        let root = dir.clone();
        let timezone = deps.fleet.timezone.clone();
        let key = id.clone();
        extra = tokio::task::spawn_blocking(move || {
            use crate::sources::routines::{
                Reading, kernel_birth, launch_agents_dir, read_routines,
            };
            let reading = Reading {
                dir: &root,
                timezone: &timezone,
                launch_agents: &launch_agents_dir(),
                births: &kernel_birth,
            };
            match read_routines(&reading, &previous, now_ms()) {
                Routines::Failed { error, .. } => Err(CallError::other(error)),
                Routines::Reading { rows, more, .. } => {
                    if let Some(row) = rows
                        .into_iter()
                        .find(|r| Some(r.name.as_str()) == key.strip_prefix("routine:"))
                    {
                        Ok(row)
                    } else if more > 0 {
                        selected_routine(&root, &timezone, &key, &previous)
                    } else {
                        Err(CallError::range(
                            "schedule is no longer configured or visible",
                        ))
                    }
                }
            }
        })
        .await
        .map_err(|e| CallError::other(e.to_string()))??;
        source_dir = dir;
        definitions.push(Definition::Routine(&extra, Path::new(&source_dir)));
    }
    let definition = definitions
        .into_iter()
        .find(|d| d.id() == id)
        .ok_or_else(|| CallError::range("schedule is no longer configured or visible"))?;
    let now = deps.now.as_ref().map_or_else(now_ms, |now| now());
    let routine_history = if let Definition::Routine(row, dir) = &definition {
        let row = (**row).clone();
        let dir = dir.to_path_buf();
        Some(
            tokio::task::spawn_blocking(move || history::read(&dir, &row))
                .await
                .map_err(|e| CallError::other(e.to_string()))?,
        )
    } else {
        None
    };
    let (task, history) = definition.describe(
        &deps.storage,
        &deps.fleet.timezone,
        now,
        true,
        routine_history,
        deps.storage.paused()?,
    )?;
    let instructions = match definition {
        Definition::Agent { agent, .. } => Some(&agent.role),
        _ => None,
    };
    let mut history = serde_json::to_value(history).expect("history serializes");
    if let Some(zone) = task["timezone"].as_str()
        && let Ok(clock) = crate::board::render::try_clock(zone)
    {
        for key in ["runs", "skips"] {
            for row in history[key].as_array_mut().into_iter().flatten() {
                if let Some(at) = row["started"].as_str().or(row["at"].as_str()) {
                    row["atLocal"] = json!(clock.day(at));
                }
            }
        }
    }
    Ok(json!({"task":task,"instructions":instructions,"history":history}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_ms;
    #[test]
    fn next_slot_uses_first_repeated_minute_and_lands_on_the_forward_transition() {
        let next = |cron, at| next_cron(cron, "America/New_York", parse_ms(at).unwrap());
        assert_eq!(
            next("30 2 * * *", "2026-03-08T06:59:00Z").as_deref(),
            Some("2026-03-08T07:00:00.000Z")
        );
        assert_eq!(
            next("30 1 * * *", "2026-11-01T05:31:00Z").as_deref(),
            Some("2026-11-02T06:30:00.000Z")
        );
        assert_eq!(
            next("0 0 29 2 *", "2024-03-01T12:00:00Z").as_deref(),
            Some("2028-02-29T05:00:00.000Z")
        );
    }
}
