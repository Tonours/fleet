//! Helpers of the step 4 daemon tests that have no TS helper of their own:
//! a `toMatchObject` for `serde_json` values, a herdr stub bound to a fake
//! herdr state directory, and a shell stub that records its arguments.
#![allow(dead_code)]

use super::common::database::open_storage;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// `expect(actual).toMatchObject(expected)`: objects match on the keys of
/// `expected`, arrays on every element and the length, scalars exactly.
pub fn subset(actual: &Value, expected: &Value) {
    match (expected, actual) {
        (Value::Object(want), Value::Object(have)) => {
            for (key, value) in want {
                subset(have.get(key).unwrap_or(&Value::Null), value);
            }
        }
        (Value::Array(want), Value::Array(have)) => {
            assert_eq!(want.len(), have.len(), "{actual} vs {expected}");
            for (have, want) in have.iter().zip(want) {
                subset(have, want);
            }
        }
        _ => assert_eq!(actual, expected),
    }
}

fn executable(path: &Path, script: &str) {
    fs::write(path, script).expect("write script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod script");
}

/// The TS tests export `FAKE_HERDR_DIR` for the whole process; threads of
/// one test binary share the environment, so the daemon is pointed at a
/// wrapper that sets it instead.
pub fn bound_herdr(binary: &Path, dir: &Path) -> PathBuf {
    let wrapper = binary.with_file_name("herdr-bound");
    executable(
        &wrapper,
        &format!(
            "#!/bin/sh\nFAKE_HERDR_DIR='{}' exec '{}' \"$@\"\n",
            dir.display(),
            binary.display()
        ),
    );
    wrapper
}

/// A stub that appends each argument list to `<dir>/calls` and, while
/// `<dir>/fail` exists, refuses with the error text in that file.
pub struct ArgvStub {
    pub binary: PathBuf,
    dir: PathBuf,
}

pub fn argv_stub(dir: &Path, name: &str) -> ArgvStub {
    let binary = dir.join(name);
    executable(
        &binary,
        &format!(
            "#!/bin/sh\nif [ -f '{d}/fail' ]; then printf '{{\"error\":{{\"code\":\"stub\",\"message\":\"%s\"}}}}' \"$(cat '{d}/fail')\" >&2; exit 1; fi\nprintf '%s\\n' \"$*\" >> '{d}/calls'\n",
            d = dir.display()
        ),
    );
    ArgvStub {
        binary,
        dir: dir.to_path_buf(),
    }
}

impl ArgvStub {
    pub fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.dir.join("calls"))
            .map(|text| text.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }

    pub fn fail_with(&self, message: &str) {
        fs::write(self.dir.join("fail"), message).expect("write failure");
    }
}

/// A `StorageError` as the TS tests make one: from a storage that failed
/// (the constructor is private to the storage module).
pub fn storage_error() -> fleet::daemon::socket::CallError {
    let dir = super::temp_dir();
    let storage = fleet::storage::db::Storage::open(dir.path().join("fleet.sqlite")).expect("open");
    storage.close().expect("close");
    match storage.session("x") {
        Err(error) => fleet::daemon::socket::CallError::Storage(error),
        Ok(_) => panic!("a closed storage must fail"),
    }
}

/// A herdr stub for `pane report-metadata`: each call appends one
/// tab-separated line (`pane`, then the flag values) to `<dir>/reports`;
/// the first line of `<dir>/failures` is consumed per call and, unless it
/// says `ok`, is the error message; while `<dir>/hold` exists it waits
/// after writing `<dir>/started`.
pub struct ReportStub {
    pub binary: PathBuf,
    pub dir: PathBuf,
}

pub fn report_stub(dir: &Path) -> ReportStub {
    let binary = dir.join("herdr");
    let d = dir.display();
    executable(
        &binary,
        &format!(
            r#"#!/bin/sh
f='{d}/failures'
if [ -s "$f" ]; then
  first=$(head -n1 "$f"); tail -n +2 "$f" > "$f.tmp"; mv "$f.tmp" "$f"
  if [ "$first" != ok ]; then printf '{{"error":{{"code":"stub","message":"%s"}}}}' "$first" >&2; exit 1; fi
fi
: > '{d}/started'
while [ -f '{d}/hold' ]; do sleep 0.02; done
pane=$3; shift 3
line="$pane"; tokens=""
while [ $# -gt 0 ]; do
  case "$1" in
    --token) tokens="$tokens$2,"; shift 2;;
    --*) line="$line	$2"; shift 2;;
    *) shift;;
  esac
done
printf '%s\t%s\n' "$line" "$tokens" >> '{d}/reports'
"#
        ),
    );
    ReportStub {
        binary,
        dir: dir.to_path_buf(),
    }
}

impl ReportStub {
    pub fn fail_next(&self, entries: &[&str]) {
        let mut text = fs::read_to_string(self.dir.join("failures")).unwrap_or_default();
        for entry in entries {
            text.push_str(entry);
            text.push('\n');
        }
        fs::write(self.dir.join("failures"), text).expect("write failures");
    }

    pub fn hold(&self, on: bool) {
        let path = self.dir.join("hold");
        if on {
            fs::write(path, "").expect("hold");
        } else {
            let _ = fs::remove_file(path);
        }
    }

    pub fn started(&self) -> bool {
        self.dir.join("started").exists()
    }

    /// One JSON object per report, in the TS `Report` shape.
    pub fn reports(&self) -> Vec<Value> {
        let text = fs::read_to_string(self.dir.join("reports")).unwrap_or_default();
        text.lines()
            .map(|line| {
                let parts: Vec<&str> = line.split('\t').collect();
                // pane, source, seq, ttl-ms, agent, display-agent, tokens
                let tokens: serde_json::Map<String, Value> = parts[6]
                    .split(',')
                    .filter(|token| !token.is_empty())
                    .filter_map(|token| token.split_once('='))
                    .map(|(key, value)| (key.to_string(), Value::String(value.to_string())))
                    .collect();
                serde_json::json!({
                    "pane": parts[0],
                    "source": parts[1],
                    "seq": parts[2].parse::<i64>().expect("seq"),
                    "ttlMs": parts[3].parse::<i64>().expect("ttl"),
                    "agent": parts[4],
                    "displayAgent": parts[5],
                    "tokens": tokens,
                })
            })
            .collect()
    }
}

pub const MINUTE: i64 = 60_000;

/// `ago(minutes)` of the daemon tests: an ISO instant in the past.
pub fn ago(minutes: i64) -> String {
    fleet::time::iso_string(fleet::time::now_ms() - minutes * MINUTE)
}

/// `loadConfig(dir)` reduced to the `FleetSpec` the daemon modules take.
pub fn spec_of(config_dir: &Path) -> fleet::config::schema::FleetSpec {
    match fleet::config::load::load_config_dir(config_dir) {
        Ok(config) => fleet::config::schema::FleetSpec {
            timezone: config.timezone,
            agents: config.agents,
            projects: config.projects.into(),
        },
        Err(errors) => panic!("{}", errors.join("\n")),
    }
}

/// `raw(dataDir, sql, ...params)`: every row of a read-only query as a JSON
/// object keyed by column name.
pub fn raw_rows(
    data_dir: &Path,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Vec<serde_json::Map<String, Value>> {
    let db = rusqlite::Connection::open_with_flags(
        data_dir.join("fleet.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("open database");
    let mut statement = db.prepare(sql).expect("prepare");
    let names: Vec<String> = statement
        .column_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    statement
        .query_map(params, |row| {
            let mut map = serde_json::Map::new();
            for (index, name) in names.iter().enumerate() {
                let value = match row.get_ref(index)? {
                    rusqlite::types::ValueRef::Null => Value::Null,
                    rusqlite::types::ValueRef::Integer(number) => Value::from(number),
                    rusqlite::types::ValueRef::Real(number) => Value::from(number),
                    rusqlite::types::ValueRef::Text(text) => {
                        Value::String(String::from_utf8_lossy(text).into_owned())
                    }
                    rusqlite::types::ValueRef::Blob(_) => Value::Null,
                };
                map.insert(name.clone(), value);
            }
            Ok(map)
        })
        .expect("query")
        .map(|row| row.expect("row"))
        .collect()
}

pub fn rows(rows: Vec<serde_json::Map<String, Value>>) -> Vec<Value> {
    rows.into_iter().map(Value::Object).collect()
}

/// The `effect-daemon` example (`test/effect-daemon.ts`), built on demand:
/// `cargo test --test <name>` builds no examples.
pub fn effect_daemon() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let profile = Path::new(env!("CARGO_BIN_EXE_fleet"))
                .parent()
                .expect("binary output directory");
            let mut build = std::process::Command::new(
                std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string()),
            );
            build
                .args([
                    "build",
                    "--example",
                    "effect-daemon",
                    "--message-format=json",
                    "--manifest-path",
                ])
                .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"));
            if profile.ends_with("release") {
                build.arg("--release");
            }
            let output = build
                .stderr(std::process::Stdio::inherit())
                .output()
                .expect("run cargo build");
            assert!(
                output.status.success(),
                "cargo build --example effect-daemon"
            );
            std::str::from_utf8(&output.stdout)
                .expect("cargo JSON output")
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).expect("cargo JSON message"))
                .filter(|message| {
                    message["reason"] == "compiler-artifact"
                        && message["target"]["name"] == "effect-daemon"
                })
                .find_map(|message| message["executable"].as_str().map(PathBuf::from))
                .expect("effect-daemon executable artifact")
        })
        .clone()
}
