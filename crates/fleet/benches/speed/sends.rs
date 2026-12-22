//! P3: from a message leaving Fleet to the agent that has read it.

use crate::common::support::run;
use crate::{Bench, TRIALS, doubles, elapsed_ms, heard, report, text};
use fleet::runtime::hc::{Hc, HcOptions, create_hc};
use fleet::runtime::{AgentStart, PromptOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const AGENTS: usize = 3;
/// Longer than the pause hc wants, so the terminal counts as quiet.
const QUIET: Duration = Duration::from_millis(1_200);
const ECHO: Duration = Duration::from_millis(20);

struct Agent {
    name: String,
    place: PathBuf,
}

pub fn measure(bench: &Bench) {
    let _server = bench.serve_terminals();
    run(async {
        let hc = create_hc(HcOptions {
            health: None,
            binary: bench.program("hc"),
            env: bench.env(),
            notifier: "/usr/bin/true".into(),
            app: None,
        });
        let mut agents = Vec::new();
        for index in 0..AGENTS {
            let name = format!("agent-{index}");
            let place = bench.root.join(&name);
            std::fs::create_dir(&place).expect("make the agent's folder");
            let place = place.canonicalize().expect("the agent's folder");
            let pane = hc
                .workspace_create(&text(&place), &name, &[])
                .await
                .expect("open a terminal")
                .pane_id;
            tokio::time::sleep(Duration::from_millis(400)).await;
            hc.agent_start(AgentStart {
                name: &name,
                kind: "claude",
                pane_id: &pane,
                timeout_ms: Some(20_000),
                args: &[],
            })
            .await
            .expect("start an agent");
            agents.push(Agent { name, place });
        }
        let (mut quiet, mut printed, mut burst) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..TRIALS {
            tokio::time::sleep(QUIET).await;
            quiet.push(send(bench, &hc, &agents[0]).await);
            // The agent echoes the message right after it has read it.
            tokio::time::sleep(ECHO).await;
            printed.push(send(bench, &hc, &agents[0]).await);
            tokio::time::sleep(QUIET).await;
            let started = Instant::now();
            tokio::join!(
                send(bench, &hc, &agents[0]),
                send(bench, &hc, &agents[1]),
                send(bench, &hc, &agents[2]),
            );
            burst.push(elapsed_ms(started));
        }
        report("P3 message to a terminal that just printed", "ms", printed);
        report("P3 message to a quiet terminal", "ms", quiet);
        report("P3 three messages to three quiet terminals", "ms", burst);
    });
}

async fn send(bench: &Bench, hc: &Hc, agent: &Agent) -> f64 {
    let before = doubles::heard(&bench.root).len();
    let message = format!("Read ticket {before} and answer, {}.", agent.name);
    let started = Instant::now();
    let options = PromptOptions {
        timeout_ms: 30_000,
        wait: false,
    };
    hc.agent_prompt(&agent.name, &message, options)
        .await
        .expect("send a message");
    let read = heard(&bench.root, before, |text| text == message).await;
    let elapsed = elapsed_ms(started);
    assert_eq!(read.place, agent.place, "another agent read the message");
    elapsed
}
