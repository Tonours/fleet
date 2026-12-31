use super::super::{ProcessInfo, ProcessSnapshot};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Bounds what a wrong exclusion can cost.
const WHOLE_READ_EVERY: Duration = Duration::from_secs(5);
/// What `/proc` lists when it has no inode for a process.
const NO_INODE: u64 = 1;

/// The processes that no followed tree can gain, by pid, with the inode that
/// tells a process from a later one under its number. A scan lists them without
/// reading them again.
///
/// The kernel gives an orphan to one of its ancestors, and a process never joins
/// a session that exists. So a process whose ancestors and session leader are
/// all outside stays outside, until one of them is followed.
#[derive(Default)]
pub struct Outsiders {
    inodes: HashMap<i32, u64>,
    whole_read_at: Option<Instant>,
}

impl Outsiders {
    /// Every `listed` process that `info` finds alive, except the outsiders.
    pub fn read(
        &mut self,
        listed: &[(i32, u64)],
        followed: &HashSet<i32>,
        now: Instant,
        mut info: impl FnMut(i32) -> Option<ProcessInfo>,
    ) -> ProcessSnapshot {
        let is_due = self
            .whole_read_at
            .is_none_or(|at| now - at >= WHOLE_READ_EVERY);
        if is_due || followed.iter().any(|pid| self.inodes.contains_key(pid)) {
            self.inodes.clear();
            self.whole_read_at = Some(now);
        }
        let inodes: HashMap<i32, u64> = listed.iter().copied().collect();
        self.inodes
            .retain(|pid, inode| inodes.get(pid) == Some(inode));
        let mut read: Vec<(i32, ProcessInfo)> = listed
            .iter()
            .filter(|(pid, _)| !self.inodes.contains_key(pid))
            .filter_map(|&(pid, _)| Some((pid, info(pid)?)))
            .collect();
        let snapshot = read.iter().copied().collect();
        read.sort_by(|(pid, info), (other_pid, other)| {
            (info.started_at_ms.total_cmp(&other.started_at_ms)).then(pid.cmp(other_pid))
        });
        for (pid, info) in read {
            let is_gone = |pid| !inodes.contains_key(&pid) && !followed.contains(&pid);
            let is_outside = |pid| self.inodes.contains_key(&pid);
            if !followed.contains(&pid)
                && inodes[&pid] != NO_INODE
                && (info.ppid == 0 || is_outside(info.ppid))
                && (info.sid == pid || is_outside(info.sid) || is_gone(info.sid))
            {
                self.inodes.insert(pid, inodes[&pid]);
            }
        }
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::run::Tracker;
    use crate::peer::caller::{Caller, classify_caller};
    use crate::peer::native::{NativeError, ProcessTable};
    use std::cell::RefCell;
    use std::rc::Rc;

    const PIDS: i32 = 48;

    fn proc(ppid: i32, sid: i32, started_at_ms: f64) -> ProcessInfo {
        ProcessInfo {
            ppid,
            pgid: sid,
            sid,
            started_at_ms,
        }
    }

    struct Reads {
        outsiders: Outsiders,
        start: Instant,
    }

    impl Reads {
        fn new() -> Self {
            Self {
                outsiders: Outsiders::default(),
                start: Instant::now(),
            }
        }

        /// The pids that a scan reads; a process without a record is a zombie.
        fn scan(
            &mut self,
            seconds: u64,
            processes: &[(i32, u64, Option<ProcessInfo>)],
            followed: &[i32],
        ) -> Vec<i32> {
            let listed: Vec<_> = processes.iter().map(|(pid, ino, _)| (*pid, *ino)).collect();
            let mut read = Vec::new();
            self.outsiders.read(
                &listed,
                &followed.iter().copied().collect(),
                self.start + Duration::from_secs(seconds),
                |pid| {
                    read.push(pid);
                    processes.iter().find(|(other, ..)| *other == pid)?.2
                },
            );
            read
        }
    }

    #[test]
    fn a_process_outside_every_tree_is_read_once_until_the_next_whole_read() {
        let mut reads = Reads::new();
        let processes = [
            (1, 11, Some(proc(0, 1, 0.0))),
            (2, 12, Some(proc(0, 0, 0.0))),
            (10, 20, Some(proc(1, 10, 1.0))),
            (11, 21, Some(proc(10, 10, 2.0))),
            (12, 22, Some(proc(10, 12, 2.0))),
            (13, 23, Some(proc(12, 12, 3.0))),
        ];
        assert_eq!(reads.scan(0, &processes, &[12]), [1, 2, 10, 11, 12, 13]);
        assert_eq!(reads.scan(1, &processes, &[12, 13]), [12, 13]);
        assert_eq!(reads.scan(4, &processes, &[12, 13]), [12, 13]);
        assert_eq!(reads.scan(5, &processes, &[12]), [1, 2, 10, 11, 12, 13]);
        assert_eq!(reads.scan(6, &processes, &[12, 11]).len(), 6);
    }

    #[test]
    fn an_unclear_process_is_read_again() {
        let mut reads = Reads::new();
        let mut processes = [
            (1, 11, Some(proc(0, 1, 0.0))),
            (10, 20, None),
            (11, 21, Some(proc(10, 1, 2.0))),
            (12, 22, Some(proc(1, 10, 2.0))),
            (13, 23, Some(proc(9, 1, 2.0))),
            (14, NO_INODE, Some(proc(1, 1, 2.0))),
            (15, 25, Some(proc(1, 9, 2.0))),
        ];
        reads.scan(0, &processes, &[]);
        assert_eq!(reads.scan(1, &processes, &[]), [10, 11, 12, 13, 14]);
        processes[1].2 = Some(proc(1, 10, 1.0));
        reads.scan(2, &processes, &[]);
        assert_eq!(reads.scan(3, &processes, &[]), [13, 14]);
        processes[6] = (15, 26, Some(proc(11, 1, 4.0)));
        assert_eq!(reads.scan(4, &processes, &[]), [13, 14, 15]);
    }

    #[derive(Clone, Copy)]
    struct Simulated {
        info: ProcessInfo,
        inode: u64,
        is_dead: bool,
        /// Its first thread ended and another one has not taken its place.
        is_blank: bool,
        adopts: bool,
    }

    /// A small process table that follows the rules of the kernel, with so few
    /// pids that each one is reused all the time.
    struct Machine {
        random: u64,
        processes: std::collections::BTreeMap<i32, Simulated>,
        cursor: i32,
        births: u64,
        /// Listed pids, not given again before the scan ends. In the kernel that needs
        /// a cursor just below the pid, and the new inode shows at the next scan.
        held: HashSet<i32>,
    }

    impl Machine {
        fn new(seed: u64) -> Self {
            let init = Simulated {
                info: proc(0, 1, 0.0),
                inode: 2,
                is_dead: false,
                is_blank: false,
                adopts: true,
            };
            Self {
                random: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
                processes: [(1, init)].into(),
                cursor: 1,
                births: 2,
                held: HashSet::new(),
            }
        }

        fn below(&mut self, limit: usize) -> usize {
            self.random ^= self.random << 13;
            self.random ^= self.random >> 7;
            self.random ^= self.random << 17;
            (self.random >> 33) as usize % limit
        }

        fn info(&self, pid: i32) -> Option<ProcessInfo> {
            let process = self.processes.get(&pid)?;
            (!process.is_dead && !process.is_blank).then_some(process.info)
        }

        fn any_alive(&mut self) -> i32 {
            let alive: Vec<i32> = (self.processes.iter())
                .filter(|(_, process)| !process.is_dead)
                .map(|(pid, _)| *pid)
                .collect();
            alive[self.below(alive.len())]
        }

        fn fork(&mut self, parent: i32) {
            let is_free = |pid: &i32| {
                !self.held.contains(pid)
                    && (self.processes.iter()).all(|(other, process)| {
                        other != pid && (process.is_dead || process.info.sid != *pid)
                    })
            };
            let next = (1..PIDS).map(|step| 2 + (self.cursor - 2 + step).rem_euclid(PIDS - 2));
            let Some(pid) = next.into_iter().find(is_free) else {
                return;
            };
            self.cursor = pid;
            self.births += 1;
            let mut child = self.processes[&parent];
            child.info.ppid = parent;
            child.info.started_at_ms = (self.births / 3) as f64;
            child.inode = self.births;
            child.is_blank = false;
            child.adopts = false;
            self.processes.insert(pid, child);
        }

        fn exit(&mut self, pid: i32) {
            let mut heir = self.processes[&pid].info.ppid;
            while self.processes[&heir].is_dead || !self.processes[&heir].adopts {
                heir = self.processes[&heir].info.ppid;
            }
            for process in self.processes.values_mut() {
                if process.info.ppid == pid {
                    process.info.ppid = heir;
                }
            }
            self.processes.get_mut(&pid).expect("alive").is_dead = true;
        }

        fn step(&mut self) {
            let pid = self.any_alive();
            let action = self.below(26);
            let process = self.processes.get_mut(&pid).expect("alive");
            match action {
                0..8 => self.fork(pid),
                8..14 if pid != 1 => self.exit(pid),
                14 | 15 => process.info.sid = pid,
                16 => process.adopts = true,
                17..20 if pid != 1 => process.is_blank = !process.is_blank,
                _ => self.reap(),
            }
        }

        fn reap(&mut self) {
            let dead: Vec<i32> = (self.processes.iter())
                .filter(|(_, process)| process.is_dead)
                .map(|(pid, _)| *pid)
                .collect();
            if !dead.is_empty() {
                let reaped = dead[self.below(dead.len())];
                self.processes.remove(&reaped);
            }
        }
    }

    impl ProcessTable for RefCell<Machine> {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            self.borrow().info(pid)
        }

        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            Ok(self.borrow().processes.keys().copied().collect())
        }
    }

    fn caller(pid: i32, tracker: &Tracker, snapshot: &ProcessSnapshot) -> Caller {
        classify_caller(
            pid,
            &|pid, at| tracker.matches(pid, at).then(|| "session".into()),
            &|_, _| None,
            &|pid| snapshot.get(&pid).copied(),
            f64::INFINITY,
        )
    }

    /// Processes start, end and take used pids during each scan. The clock stands
    /// still, so no whole read hides a process left out by mistake.
    #[test]
    fn trees_and_callers_stay_the_same_as_with_whole_reads() {
        let now = Instant::now();
        let (mut whole, mut partial, mut sessions, mut owners) = (0, 0, 0, 0);
        for seed in 1..=60 {
            let machine = Rc::new(RefCell::new(Machine::new(seed)));
            let mut outsiders = Outsiders::default();
            let mut trackers: Vec<(Tracker, Tracker)> = Vec::new();
            for scan in 0..150 {
                let below = |limit| machine.borrow_mut().below(limit);
                trackers.retain(|(tracker, _)| !tracker.pids().is_empty());
                if below(3) == 0 && trackers.len() < 4 {
                    let root = machine.borrow_mut().any_alive();
                    if root != 1 {
                        let follow = || Tracker::new(machine.clone(), root);
                        trackers.push((follow(), follow()));
                    }
                }
                if below(30) == 0 && !trackers.is_empty() {
                    trackers.remove(below(trackers.len()));
                }
                let listed: Vec<_> = (machine.borrow().processes.iter())
                    .map(|(pid, process)| (*pid, process.inode))
                    .collect();
                machine.borrow_mut().held = listed.iter().map(|(pid, _)| *pid).collect();
                let mut snapshot = ProcessSnapshot::new();
                for (pid, _) in &listed {
                    if below(3) == 0 {
                        machine.borrow_mut().step();
                    }
                    if let Some(info) = machine.borrow().info(*pid) {
                        snapshot.insert(*pid, info);
                    }
                }
                machine.borrow_mut().held.clear();
                let followed = trackers.iter().flat_map(|(_, new)| new.pids()).collect();
                let kept =
                    outsiders.read(&listed, &followed, now, |pid| snapshot.get(&pid).copied());
                whole += snapshot.len();
                partial += kept.len();
                for (old, new) in &trackers {
                    old.scan(Some(&snapshot));
                    new.scan(Some(&kept));
                    for (pid, info) in &snapshot {
                        let expected = caller(*pid, old, &snapshot);
                        let found = caller(*pid, new, &snapshot);
                        assert_eq!(found, expected, "seed {seed}, scan {scan}, caller {pid}");
                        sessions += usize::from(matches!(expected, Caller::Session { .. }));
                        owners += usize::from(expected == Caller::Owner);
                        let is_same =
                            new.matches_group(*pid, info) == old.matches_group(*pid, info);
                        assert!(is_same, "seed {seed}, scan {scan}, pid {pid}");
                    }
                    assert_eq!(new.pids(), old.pids(), "seed {seed}, scan {scan}");
                }
                for _ in 0..below(12) {
                    machine.borrow_mut().step();
                }
            }
        }
        assert!(
            sessions > 10_000 && owners > 10_000,
            "{sessions} and {owners}"
        );
        assert!(partial < whole, "{partial} of {whole}");
    }
}
