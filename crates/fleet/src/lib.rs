//! fleet: a file-for-file Rust port of the TypeScript implementation.
//!
//! Conventions every module follows:
//!
//! - One Rust module per TS file, same responsibilities, function names in
//!   snake_case (`src/config/load.ts` is `config::load`). SQL, strings and
//!   user-facing messages stay byte-identical to the TS.
//! - Time: where the TS takes a `now` or a clock, take a [`time::Clock`]
//!   (`&dyn Fn() -> i64`, ms since the epoch). ISO strings come from
//!   [`time::iso_string`], formatted like JS `toISOString()`.
//! - JSON: `serde_json` with `preserve_order`; where output is serialized,
//!   struct field order is the TS object key order, with
//!   `#[serde(rename_all = "camelCase")]` where the TS uses camelCase.
//! - Errors: small typed enums or structs implementing
//!   `std::error::Error` + `Display`, text equal to the TS message. No
//!   anyhow, thiserror or clap.
//! - No `unsafe` outside `peer::native`. No `unwrap()` in non-test code
//!   except where provably infallible, with a comment.
//! - Tests are integration tests under `tests/`, one file per TS test file;
//!   each TS `it(...)` becomes a `#[test]` preceded by `// it: <TS name>`
//!   (or `// not ported: <reason>`); shared helpers live in `tests/common`.

pub mod args;
pub mod board;
pub mod cli;
pub mod client;
pub mod config;
pub mod control;
pub mod daemon;
mod errno;
mod exec;
pub mod harness;
pub mod health;
pub mod host;
pub mod ids;
pub mod json;
pub mod paths;
pub mod peer;
mod phones;
pub mod platform;
pub mod runtime;
pub mod schedule;
pub mod service;
pub mod sources;
pub mod storage;
pub mod time;
pub mod tools;

pub mod watchdog;

#[cfg(test)]
extern crate self as fleet;
#[cfg(test)]
#[path = "../tests/common/database.rs"]
mod database;
