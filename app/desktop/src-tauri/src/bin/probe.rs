//! Check the same native transport without printing project or question text.
use fleet_desktop::{Target, snapshot};
use std::process::ExitCode;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let target = match std::env::args().nth(1).as_deref() {
        Some("local") => Target::Local,
        Some("macbook-work") => Target::MacbookWork,
        _ => {
            eprintln!("Usage: probe local|macbook-work");
            return ExitCode::FAILURE;
        }
    };
    match snapshot(target).await {
        Ok(s) => {
            println!(
                "at={} paused={} threads={} questions={} sources={} own_prs={:?} review_requests={:?}",
                s.at,
                s.paused,
                s.threads.items.len(),
                s.needs_you.questions.items.len(),
                s.sources.len(),
                s.prs.as_ref().map(|p| p.total),
                s.prs.and_then(|p| p.requests.map(|r| r.len()))
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e:?}");
            ExitCode::FAILURE
        }
    }
}
