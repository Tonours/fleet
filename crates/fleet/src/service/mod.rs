//! The launchd service: `fleet-service setup|activate|update|remove`.
mod herdr_pack;
mod launchd;
pub use launchd::{daemon_log, watchdog_log};
pub mod setup;
