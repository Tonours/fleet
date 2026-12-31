//! P16: `thread-steer` to a thread whose agent works, from the end of its turn to the agent that
//! has read it. The agent is Codex: into Claude Code Fleet types a steer during the turn.

use crate::common::support::{Setup, run};
use crate::common::{FleetFixture, write_fleet};
use crate::doubles::{GitHub, RESTS};
use crate::starts::{config, options, request};
use crate::steers::{GOLDEN, PASS_MS, copies, places, read, seed, thread};
use crate::threads::{Repos, repos};
use crate::{Bench, TRIALS, elapsed_ms, report};
use fleet::daemon::daemon::start_daemon;
use serde_json::json;
use std::path::Path;
use std::time::Instant;

const THREADS: usize = 6;
/// Longer than the steer takes to be recorded.
const SHORTEST_TURN_MS: f64 = 3_000.;

/// The Fleet of the other timings, with threads that run Codex.
pub fn codex(bench: &Bench, repos: &Repos) -> FleetFixture {
    let mut fleet = config(bench, Path::new(&repos.clone));
    let binary = format!("[binaries]\ncodex = \"{}\"", bench.program("codex"));
    fleet.toml = fleet.toml.map(|toml| toml.replace("[binaries]", &binary));
    for (_, project) in fleet.projects.iter_mut().flatten() {
        *project = project.replace("kind: claude", "kind: codex");
    }
    fleet
}

pub fn measure(bench: &Bench) {
    let _server = bench.serve_terminals();
    GitHub::new(&bench.bin()).save();
    let repos = repos();
    let setup = Setup::with_fleet(write_fleet(codex(bench, &repos)));
    let places = places(bench, THREADS);
    seed(&setup, &places);
    run(async {
        let daemon = start_daemon(options(bench, &setup))
            .await
            .expect("start Fleet");
        for place in &places {
            read(bench, place, "Go on.").await;
        }
        let steered = places.iter().enumerate().map(|(index, place)| {
            let socket = &daemon.socket_path;
            let steer = async move |words: &str| {
                let steer = json!({"id": thread(index), "request": words});
                request(socket, json!({"method": "thread-steer", "params": steer})).await;
            };
            async move {
                let mut times = Vec::new();
                for trial in (index..TRIALS).step_by(THREADS) {
                    let spread = PASS_MS * (trial as f64 * GOLDEN).fract();
                    let turn = (SHORTEST_TURN_MS + spread).round();
                    let work = format!("Work for {turn} ms.");
                    steer(&work).await;
                    read(bench, place, &work).await;
                    let words = format!("Steer {trial}.");
                    steer(&words).await;
                    read(bench, place, &format!("{RESTS} {turn} ms.")).await;
                    let rested = Instant::now();
                    assert_eq!(copies(bench, place, &words), 0, "typed during the turn");
                    read(bench, place, &words).await;
                    times.push(elapsed_ms(rested));
                }
                times
            }
        });
        let times = futures_util::future::join_all(steered).await.concat();
        for (index, place) in places.iter().enumerate() {
            for trial in (index..TRIALS).step_by(THREADS) {
                assert_eq!(copies(bench, place, &format!("Steer {trial}.")), 1);
            }
        }
        daemon.stop().await.expect("stop Fleet");
        report(
            "P16 steer to a working agent, from its rest to its read",
            "ms",
            times,
        );
    });
}
