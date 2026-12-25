use crate::common::temp_dir;
use fleet::daemon::slack::Slack;
use fleet::daemon::slack::api::SlackApi;
use fleet::health::Recorder;
use serde_json::{Value, json};
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

/// The start of every fake `curl`. It is Perl, one process, where a shell starts
/// ten programs for a call and a test makes dozens of calls. `$dir` is the folder
/// of its files, `$call` its standard input and `$method` the API method.
const CURL_START: &str = r#"#!/usr/bin/perl
use strict;
my ($dir) = $0 =~ m{^(.*)/};
my $call = do { local $/; <STDIN> } // '';
my ($method) = ($call =~ m{^url = ".*/api/(.*)"$}m, '');

sub text { open my $file, '<', "$dir/$_[0]" or return ''; local $/; <$file> // '' }
sub add { open my $file, '>>', "$dir/$_[0]" or die "$_[0]: $!"; print $file $_[1] }
# A reader sees the whole text or none of it.
sub keep {
    my ($name, $text) = @_;
    open my $file, '>', "$dir/$name.$$" or die "$name: $!";
    print $file $text;
    close $file or die "$name: $!";
    rename "$dir/$name.$$", "$dir/$name" or die "$name: $!";
}
# One at a time among the calls in progress.
sub alone { open my $lock, '>', "$dir/lock" or die "lock: $!"; flock $lock, 2 or die "lock: $!"; $_[0]->() }
sub count { my ($name) = @_; alone(sub { my $n = 1 + (text($name) || 0); keep($name, "$n\n"); $n }) }
# Keeps the call under its number, then says there is one more.
sub numbered { alone(sub { my $n = 1 + (text('n') || 0); keep("call.$n", $call); keep('n', "$n\n"); $n }) }
# Takes the first line queued for the method: its body, a tab and its status.
sub queued {
    alone(sub {
        my ($line, $rest) = split /\n/, text("reply.$method"), 2;
        return unless defined $line;
        keep("reply.$method", $rest);
        join "\n", split /\t/, $line, 2;
    })
}
"#;

const CURL: &str = r#"
keep('curl.args', join '', map { "$_\n" } @ARGV);
keep('curl.stdin', $call);
add('calls', "call\n");
-f "$dir/reply" or exit 1;
print text('reply');
"#;

const SECURITY: &str = r#"#!/bin/sh
dir="${0%/*}"
printf '%s\n' "$@" > "$dir/security.args"
if [ -f "$dir/key" ]; then exec cat "$dir/key"; else echo "not found" >&2; exit 44; fi
"#;

pub(crate) struct Fake {
    pub(crate) dir: TempDir,
    pub(crate) api: SlackApi,
}

impl Fake {
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub(crate) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).expect("read")
    }

    pub(crate) fn calls(&self) -> usize {
        fs::read_to_string(self.path("calls")).map_or(0, |text| text.lines().count())
    }

    pub(crate) fn key(&self, text: &str) {
        fs::write(self.path("key"), text).expect("key");
    }

    pub(crate) fn reply(&self, text: &str) {
        fs::write(self.path("reply"), text).expect("reply");
    }
}

pub(crate) fn write_script(path: &Path, text: &str) {
    fs::write(path, text).expect("write script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
}

/// Writes a fake `curl` that gives these answers.
pub(crate) fn write_curl(path: &Path, answers: &str) {
    write_script(path, &format!("{CURL_START}{answers}"));
}

/// The sweep that a Slack service does by itself when it starts. Until the service has read the
/// keychain, that sweep has seen nothing yet.
#[derive(Default)]
pub(crate) struct FirstSweep(Rc<Cell<bool>>);

impl FirstSweep {
    /// The health recorder asks for the time when a program ends, and the keychain is the first one.
    pub(crate) fn watch(&self, api: SlackApi) -> SlackApi {
        let read = Rc::clone(&self.0);
        let ended = move || {
            read.set(true);
            0
        };
        api.with_health(Recorder::new(Rc::new(|_| {}), Rc::new(ended)))
    }

    /// Exactly one sweep: the first one while it is still to come, since another beside it would
    /// send what the first makes ready.
    pub(crate) async fn or_sweep(&self, slack: &Slack) {
        if self.0.get() {
            return slack.sweep().await;
        }
        let read = async {
            while !self.0.get() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), read)
            .await
            .expect("the service reads the keychain when it starts");
    }
}

pub(crate) fn fake() -> Fake {
    let dir = temp_dir();
    write_curl(&dir.path().join("curl"), CURL);
    write_script(&dir.path().join("security"), SECURITY);
    let api = SlackApi::new(
        dir.path().join("curl").to_str().expect("path"),
        dir.path().join("security").to_str().expect("path"),
    );
    Fake { dir, api }
}

fn unquote(value: &str) -> String {
    let inner = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("quoted");
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(char) = chars.next() {
        if char != '\\' {
            out.push(char);
            continue;
        }
        match chars.next().expect("escape") {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn config_value(stdin: &str, key: &str) -> Vec<String> {
    stdin
        .lines()
        .filter_map(|line| line.strip_prefix(&format!("{key} = ")))
        .map(unquote)
        .collect()
}

thread_local! {
    pub(crate) static ANSWER_HOOK_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn slack_actions(
    storage: &std::rc::Rc<fleet::storage::db::Storage>,
    topo: fleet::daemon::slack::TopoFn,
    restart: std::rc::Rc<dyn Fn() -> String>,
    chief: fleet::daemon::slack::ChiefDeps,
    now: Option<std::rc::Rc<dyn Fn() -> i64>>,
) -> fleet::daemon::slack::SlackActions {
    use fleet::config::schema::FleetSpec;
    use fleet::daemon::asks::{AsksOptions, create_asks};
    use fleet::daemon::proposals::{ProposalsOptions, create_proposals};
    use std::collections::HashMap;
    use std::rc::Rc;
    let spec = FleetSpec {
        timezone: "Europe/Paris".into(),
        agents: Vec::new(),
        projects: Vec::new().into(),
    };
    let mut asks = AsksOptions::new(Rc::clone(storage), spec.clone());
    asks.now = now.clone();
    asks.on_thread_answer = Some(Rc::new(|_, _| {
        if ANSWER_HOOK_FAILS.with(std::cell::Cell::get) {
            Err(fleet::daemon::socket::CallError::other(
                "answer hook failed",
            ))
        } else {
            Ok(())
        }
    }));
    let mut proposals = ProposalsOptions::new(Rc::clone(storage), spec, Rc::new(HashMap::new()));
    proposals.now = now;
    proposals.appliers.insert(
        "fleet.project".to_string(),
        Rc::new(|_: &Value| Ok("applied".to_string())),
    );
    fleet::daemon::slack::SlackActions {
        act: std::rc::Rc::new(|_, _| Box::pin(async { Ok(()) })),
        start: std::rc::Rc::new(|_| Box::pin(async { Err("no start".to_string()) })),
        review: std::rc::Rc::new(|_, _| Box::pin(async { Err("no review".to_string()) })),
        review_approval: std::rc::Rc::new(|_| {
            Box::pin(async { Ok(fleet::daemon::prs::Approval::Pending) })
        }),
        review_posted: std::rc::Rc::new(|_| Box::pin(async { Ok(None) })),
        review_activity: std::rc::Rc::new(|_, _| {
            Box::pin(async { Err("no review activity".to_string()) })
        }),
        investigate: std::rc::Rc::new(|_| Box::pin(async { Err("no investigate".to_string()) })),
        fix: std::rc::Rc::new(|_| Box::pin(async { Err("no fix".to_string()) })),
        fix_ticket: fleet::daemon::slack::FixActions {
            draft: std::rc::Rc::new(|_| {
                Box::pin(async { fleet::daemon::slack::TicketDraft::Waiting })
            }),
            preflight: std::rc::Rc::new(|_, _| Box::pin(async { Ok(None) })),
            create: std::rc::Rc::new(|_, _, _, _| {
                Box::pin(async { fleet::daemon::slack::FixCreateOutcome::Unknown })
            }),
            lookup: std::rc::Rc::new(|_| {
                Box::pin(async { fleet::daemon::slack::FixLookup::Unknown })
            }),
            take: std::rc::Rc::new(|_, _| Box::pin(async { "no take".to_string() })),
        },
        ticket_result: std::rc::Rc::new(|_| {
            Box::pin(async { fleet::daemon::slack::TicketResult::Waiting })
        }),
        pause: std::rc::Rc::new(|| Box::pin(async { Ok("fleet is paused.".to_string()) })),
        resume: std::rc::Rc::new(|| Box::pin(async { Ok("fleet resumed.".to_string()) })),
        resolve: std::rc::Rc::new(|_| Box::pin(async { Ok(()) })),
        relaunch: std::rc::Rc::new(|_| Box::pin(async { Ok(()) })),
        activity: std::rc::Rc::new(|_| Vec::new()),
        asks: create_asks(asks),
        proposals: create_proposals(proposals),
        topo,
        restart,
        chief,
    }
}

pub(crate) fn pr_body(number: i64, title: &str) -> Value {
    json!({
        "repo": "o/r",
        "number": number,
        "url": format!("https://github.com/o/r/pull/{number}"),
        "title": title,
        "branch": "fix",
        "head": "a".repeat(40),
    })
}

pub(crate) fn owner_event(
    storage: &fleet::storage::db::Storage,
    kind: fleet::storage::db::EventKind,
    subject: &str,
    body: Value,
    at: &str,
) -> String {
    let added = storage
        .apply_events(
            &fleet::storage::db::EventChanges {
                events: vec![fleet::storage::db::NewEvent {
                    kind,
                    subject: subject.to_string(),
                    body,
                    thread: None,
                }],
                ..fleet::storage::db::EventChanges::default()
            },
            at,
        )
        .expect("event");
    added[0].clone()
}

pub(crate) fn idle_chief() -> fleet::daemon::slack::ChiefDeps {
    fleet::daemon::slack::ChiefDeps {
        agent: None,
        cwd: "/tmp".into(),
        agents: Vec::new(),
        unavailable: Vec::new(),
        run_one_shot: std::rc::Rc::new(|_| {
            Box::pin(async { Err(fleet::daemon::socket::CallError::other("no chief")) })
        }),
        run_inspection: std::rc::Rc::new(|_| {
            Box::pin(async { Err(fleet::daemon::socket::CallError::other("no chief")) })
        }),
    }
}

pub(crate) fn idle_topo() -> fleet::daemon::slack::TopoFn {
    std::rc::Rc::new(|_| Box::pin(async { Ok(None) }))
}
