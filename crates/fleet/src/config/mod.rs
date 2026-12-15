//! The fleet configuration: `fleet.toml`, agent files, schemas and checks.

pub mod checks;
pub mod cron;
pub mod load;
pub mod schema;

pub mod superagent;

/// GitHub scope is the exact owner, independent of the selected Desktop target.
pub fn in_orgs(orgs: &[String], repo: &str) -> bool {
    orgs.is_empty()
        || repo
            .split_once('/')
            .is_some_and(|(owner, _)| orgs.iter().any(|org| org.eq_ignore_ascii_case(owner)))
}
