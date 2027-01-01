//! The daemon and its watchdog as services of the host:
//! `fleet-service setup|activate|update|remove`.
mod agent;
mod herdr_pack;
mod launchd;
pub mod manager;
pub mod setup;
pub(crate) mod systemd;

pub use agent::{daemon_log, watchdog_log};
pub(crate) use herdr_pack::INSTALLED;
