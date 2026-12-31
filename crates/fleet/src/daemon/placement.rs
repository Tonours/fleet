//! Where a thread start goes: on this machine, or on another one of
//! `[balancer]`. A pure rule over readings taken at the start itself.

use crate::config::schema::Balancer;
use crate::host::load::Load;
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// Percent of the last minute spent waiting for memory, past which a machine
/// takes nothing more.
const MAX_MEMORY_PRESSURE: f64 = 5.0;
/// CPUs from which a machine takes threads with a repo, unless told otherwise.
const CODE_CPUS: u64 = 8;

pub struct Ask<'a> {
    pub project: &'a str,
    /// `owner/name`, lowercased; `None` for a discussion.
    pub repo: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub name: String,
    pub load: Load,
    pub paused: bool,
    /// Threads starting, working or blocked, workers included.
    pub running: u64,
    /// The repos of each project, as `owner/name`, lowercased.
    pub projects: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Hub,
    On(String),
}

struct Candidate<'a> {
    reading: &'a Reading,
    hub: bool,
    capacity: u64,
}

/// `workers` holds the machines that answered, `hub` is `None` when it keeps no
/// thread. With no machine fit for the start it stays on the hub, as without a
/// balancer.
pub fn place(ask: &Ask, settings: &Balancer, hub: Option<&Reading>, workers: &[Reading]) -> Place {
    let own = hub.map(|hub| (hub, true, settings.threads, None));
    let others = workers.iter().filter_map(|reading| {
        let machine = settings.machines.iter().find(|m| m.name == reading.name)?;
        Some((reading, false, machine.threads, machine.code))
    });
    own.into_iter()
        .chain(others)
        .filter(|(reading, _, _, code)| fits(ask, settings, reading, *code))
        .map(|(reading, hub, threads, _)| Candidate {
            reading,
            hub,
            capacity: threads.unwrap_or((reading.load.cpus / 2).max(1)),
        })
        .filter(|candidate| candidate.reading.running < candidate.capacity)
        .min_by(|a, b| prefer(ask, a, b))
        .filter(|best| !best.hub)
        .map_or(Place::Hub, |best| Place::On(best.reading.name.clone()))
}

fn fits(ask: &Ask, settings: &Balancer, reading: &Reading, code: Option<bool>) -> bool {
    let load = &reading.load;
    let Some(repos) = reading.projects.get(ask.project) else {
        return false;
    };
    !reading.paused
        && load.memory_available_mb >= settings.min_memory_gb * 1024
        && load.disk_free_mb >= settings.min_disk_gb * 1024
        && load.memory_pressure <= MAX_MEMORY_PRESSURE
        && ask.repo.is_none_or(|repo| {
            code.unwrap_or(load.cpus >= CODE_CPUS) && repos.iter().any(|known| known == repo)
        })
}

/// A discussion leaves the big machines free; a thread with a repo goes where
/// the smallest share is taken.
fn prefer(ask: &Ask, a: &Candidate, b: &Candidate) -> Ordering {
    let first = match ask.repo {
        None => a.reading.load.cpus.cmp(&b.reading.load.cpus),
        Some(_) => {
            let share = |c: &Candidate, other: &Candidate| {
                u128::from(c.reading.running) * u128::from(other.capacity)
            };
            share(a, b).cmp(&share(b, a))
        }
    };
    first
        .then(b.hub.cmp(&a.hub))
        .then_with(|| {
            let memory = |c: &Candidate| c.reading.load.memory_available_mb;
            memory(b).cmp(&memory(a))
        })
        .then_with(|| a.reading.name.cmp(&b.reading.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::schema::Machine;

    const REPO: &str = "acme/app";
    const CODE: Ask = Ask {
        project: "app",
        repo: Some(REPO),
    };
    const TALK: Ask = Ask {
        project: "app",
        repo: None,
    };

    fn reading(name: &str, cpus: u64) -> Reading {
        Reading {
            name: name.to_string(),
            load: Load {
                cpus,
                memory_available_mb: 10_000,
                memory_pressure: 0.0,
                disk_free_mb: 100_000,
            },
            paused: false,
            running: 0,
            projects: BTreeMap::from([("app".to_string(), vec![REPO.to_string()])]),
        }
    }

    fn settings(machines: &[&str]) -> Balancer {
        Balancer {
            enabled: true,
            machines: machines
                .iter()
                .map(|name| Machine {
                    name: name.to_string(),
                    ssh: name.to_string(),
                    threads: None,
                    code: None,
                    hours: None,
                })
                .collect(),
            ..Balancer::default()
        }
    }

    fn on(name: &str) -> Place {
        Place::On(name.to_string())
    }

    // it: sends a discussion to the smallest machine and code to a machine with 8 CPUs
    #[test]
    fn sends_a_discussion_to_the_smallest_machine_and_code_to_a_machine_with_8_cpus() {
        let set = settings(&["mini", "i7"]);
        let hub = Reading {
            running: 1,
            ..reading("hub", 16)
        };
        let workers = [reading("mini", 4), reading("i7", 8)];
        assert_eq!(place(&TALK, &set, Some(&hub), &workers), on("mini"));
        assert_eq!(place(&CODE, &set, Some(&hub), &workers), on("i7"));
        assert_eq!(place(&CODE, &set, Some(&hub), &workers[..1]), Place::Hub);
        assert_eq!(
            place(&CODE, &set, Some(&hub), &[reading("i7", 7)]),
            Place::Hub
        );
    }

    // it: lets the settings of a machine decide on code and on its capacity
    #[test]
    fn lets_the_settings_of_a_machine_decide_on_code_and_on_its_capacity() {
        let hub = Reading {
            running: 1,
            ..reading("hub", 16)
        };
        let mut set = settings(&["mini"]);
        set.machines[0].code = Some(true);
        assert_eq!(
            place(&CODE, &set, Some(&hub), &[reading("mini", 4)]),
            on("mini")
        );
        set.machines[0].code = Some(false);
        assert_eq!(
            place(&CODE, &set, Some(&hub), &[reading("mini", 16)]),
            Place::Hub
        );
        assert_eq!(
            place(&TALK, &set, Some(&hub), &[reading("mini", 4)]),
            on("mini")
        );
        let two = [Reading {
            running: 2,
            ..reading("mini", 4)
        }];
        assert_eq!(place(&TALK, &set, Some(&hub), &two), Place::Hub);
        set.machines[0].threads = Some(3);
        assert_eq!(place(&TALK, &set, Some(&hub), &two), on("mini"));
        set.machines[0].threads = Some(2);
        assert_eq!(place(&TALK, &set, Some(&hub), &two), Place::Hub);
    }

    // it: drops a machine at each limit and takes it right at the edge
    #[test]
    fn drops_a_machine_at_each_limit_and_takes_it_right_at_the_edge() {
        let set = settings(&["mini"]);
        let hub = reading("hub", 16);
        let with = |change: fn(&mut Reading)| {
            let mut mini = reading("mini", 4);
            change(&mut mini);
            place(&TALK, &set, Some(&hub), &[mini])
        };
        assert_eq!(with(|m| m.load.memory_available_mb = 3072), on("mini"));
        assert_eq!(with(|m| m.load.memory_available_mb = 3071), Place::Hub);
        assert_eq!(with(|m| m.load.disk_free_mb = 15 * 1024), on("mini"));
        assert_eq!(with(|m| m.load.disk_free_mb = 15 * 1024 - 1), Place::Hub);
        assert_eq!(with(|m| m.load.memory_pressure = 5.0), on("mini"));
        assert_eq!(with(|m| m.load.memory_pressure = 5.01), Place::Hub);
        assert_eq!(with(|m| m.running = 1), on("mini"));
        assert_eq!(with(|m| m.running = 2), Place::Hub);
        assert_eq!(with(|m| m.paused = true), Place::Hub);
        assert_eq!(with(|m| m.projects.clear()), Place::Hub);
        assert_eq!(with(|m| m.name = "stranger".to_string()), Place::Hub);
    }

    // it: needs the repo for code only
    #[test]
    fn needs_the_repo_for_code_only() {
        let set = settings(&["i7"]);
        let hub = Reading {
            running: 4,
            ..reading("hub", 16)
        };
        let mut i7 = reading("i7", 8);
        assert_eq!(place(&CODE, &set, Some(&hub), &[i7.clone()]), on("i7"));
        i7.projects.insert("app".to_string(), Vec::new());
        assert_eq!(place(&CODE, &set, Some(&hub), &[i7.clone()]), Place::Hub);
        assert_eq!(place(&TALK, &set, Some(&hub), &[i7]), on("i7"));
    }

    // it: spreads code by share of capacity, the hub first on a tie
    #[test]
    fn spreads_code_by_share_of_capacity_the_hub_first_on_a_tie() {
        let set = settings(&["i7"]);
        let mut hub = reading("hub", 16);
        let mut i7 = reading("i7", 8);
        let mut placed = Vec::new();
        for _ in 0..12 {
            match place(&CODE, &set, Some(&hub), &[i7.clone()]) {
                Place::Hub => hub.running += 1,
                Place::On(_) => i7.running += 1,
            }
            placed.push((hub.running, i7.running));
        }
        assert_eq!(placed[..3], [(1, 0), (1, 1), (2, 1)]);
        assert_eq!(placed[11], (8, 4));
        assert_eq!(place(&CODE, &set, Some(&hub), &[i7]), Place::Hub);
    }

    // it: leaves a hub short of memory for a machine that has some
    #[test]
    fn leaves_a_hub_short_of_memory_for_a_machine_that_has_some() {
        let set = settings(&["i7", "i9"]);
        let mut hub = reading("hub", 16);
        hub.load.memory_available_mb = 1000;
        let mut i7 = reading("i7", 8);
        i7.running = 1;
        assert_eq!(place(&CODE, &set, Some(&hub), &[i7.clone()]), on("i7"));
        let mut i9 = i7.clone();
        i9.name = "i9".to_string();
        assert_eq!(
            place(&CODE, &set, Some(&hub), &[i9.clone(), i7.clone()]),
            on("i7")
        );
        i9.load.memory_available_mb += 1;
        assert_eq!(place(&CODE, &set, Some(&hub), &[i7.clone(), i9]), on("i9"));
        i7.load.memory_available_mb = 1000;
        assert_eq!(place(&CODE, &set, Some(&hub), &[i7]), Place::Hub);
    }
}
