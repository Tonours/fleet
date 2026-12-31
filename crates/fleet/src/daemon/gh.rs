use crate::time::{iso_string, now_ms, parse_ms};
use std::cell::Cell;

const PAUSE_MS: i64 = 15 * 60_000;
/// How far the clock of this machine can be ahead of the one of GitHub.
const RESET_MARGIN_MS: i64 = 5_000;

thread_local! {
    static PAUSED_UNTIL: Cell<i64> = const { Cell::new(0) };
    static RESETS_AT: Cell<i64> = const { Cell::new(0) };
    static SECONDARY_UNTIL: Cell<i64> = const { Cell::new(0) };
}

/// When GitHub said that the hourly budget comes back.
pub fn resets_at(iso: &str) {
    if let Some(at) = parse_ms(iso) {
        RESETS_AT.set(at);
    }
}

/// A fixed while, or less when the hourly budget is back before it. A secondary
/// limit has no such time, and a refusal of the other kind does not shorten it.
fn pause_end(secondary: bool) -> i64 {
    let now = now_ms();
    let longest = now + PAUSE_MS;
    if secondary {
        SECONDARY_UNTIL.set(longest);
        return longest;
    }
    let back = RESETS_AT.get() + RESET_MARGIN_MS;
    let until = if back > now {
        back.min(longest)
    } else {
        longest
    };
    until.max(SECONDARY_UNTIL.get())
}

pub fn paused() -> bool {
    PAUSED_UNTIL.get() > now_ms()
}

pub use crate::config::in_orgs;

/// A GitHub hiccup that one more try usually clears: a server error or a
/// dropped connection, read from gh's stderr, the lines after the one-line
/// command. A command timeout has no stderr and is excluded: retrying it
/// doubles the wait.
pub fn transient(error: &str) -> bool {
    let Some((_, stderr)) = error.split_once('\n') else {
        return false;
    };
    let lower = stderr.to_lowercase();
    [
        "http 500",
        "http 502",
        "http 503",
        "http 504",
        "i/o timeout",
        "connection reset",
        "stream error",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// GitHub was never reached, so asking again now fails the same way. Another
/// host that is out of reach says nothing of GitHub.
pub fn unreachable(error: &str) -> bool {
    error.contains("api.github.com")
        && (error.contains("error connecting to ") || error.contains("dial tcp"))
}

pub fn checked(read: Result<String, String>, log: impl Fn(&str)) -> Result<String, String> {
    if let Err(error) = &read {
        let lower = error.to_lowercase();
        let secondary = lower.contains("secondary rate limit");
        if secondary || lower.contains("api rate limit") {
            let tripped = !paused();
            let until = pause_end(secondary);
            PAUSED_UNTIL.set(until);
            if tripped {
                log(&format!(
                    "gh: GitHub API rate limit reached; background reads pause until {}",
                    iso_string(until)
                ));
            }
        }
    }
    read
}

#[cfg(test)]
mod tests {
    use super::{in_orgs, transient, unreachable};

    #[test]
    fn only_github_out_of_reach_is_an_outage() {
        for said in [
            "error connecting to api.github.com",
            "Post \"https://api.github.com/graphql\": dial tcp: no such host",
        ] {
            assert!(unreachable(said), "{said}");
        }
        for said in [
            "error connecting to git.acme.test",
            "Post \"https://git.acme.test/api/graphql\": dial tcp: no such host",
            "Post \"https://api.github.com/graphql\": HTTP 502",
        ] {
            assert!(!unreachable(said), "{said}");
        }
    }

    #[test]
    fn transient_reads_only_the_stderr_of_gh() {
        let failed = |binary: &str, stderr: &str| {
            format!("{binary} failed: Command failed: {binary} api graphql -f q=x\n{stderr}")
        };
        for stderr in [
            "gh: HTTP 502 \n",
            "gh: HTTP 504",
            "gh: HTTP 500: Something went wrong",
            "Post \"https://api.github.com/graphql\": read tcp: i/o timeout",
            "read: connection reset by peer",
            "stream error: stream ID 1; CANCEL",
        ] {
            assert!(
                transient(&failed("/opt/homebrew/bin/gh", stderr)),
                "{stderr}"
            );
        }
        let odd = "/opt/stream error/bin/gh";
        assert!(!transient(&failed(odd, "gh: Bad credentials (HTTP 401)")));
        assert!(!transient(&format!("{odd} timed out after 60000 ms")));
        assert!(!transient("/opt/homebrew/bin/gh timed out after 60000 ms"));
    }

    #[test]
    fn in_orgs_matches_the_repo_owner_without_case() {
        let orgs = vec!["AcmeCompany".to_string()];
        assert!(in_orgs(&orgs, "acmecompany/api-node-sdk"));
        assert!(in_orgs(&orgs, "AcmeCompany/acmecompany-server"));
        for repo in [
            "Tonours/fleet",
            "hercemer42/canopy",
            "acmecompany-labs/x",
            "x/acmecompany",
            "acmecompany",
        ] {
            assert!(!in_orgs(&orgs, repo), "{repo}");
        }
        assert!(in_orgs(&[], "Tonours/fleet"));
    }
}
