use crate::time::{iso_string, now_ms};
use std::cell::Cell;

const PAUSE_MS: i64 = 15 * 60_000;

thread_local! {
    static PAUSED_UNTIL: Cell<i64> = const { Cell::new(0) };
}

pub fn paused() -> bool {
    PAUSED_UNTIL.get() > now_ms()
}

pub fn in_orgs(orgs: &[String], repo: &str) -> bool {
    orgs.is_empty()
        || repo
            .split_once('/')
            .is_some_and(|(owner, _)| orgs.iter().any(|org| org.eq_ignore_ascii_case(owner)))
}

pub fn checked(read: Result<String, String>, log: impl Fn(&str)) -> Result<String, String> {
    if let Err(error) = &read {
        let lower = error.to_lowercase();
        if lower.contains("api rate limit") || lower.contains("secondary rate limit") {
            let tripped = !paused();
            let until = now_ms() + PAUSE_MS;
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
    use super::in_orgs;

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
