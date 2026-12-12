use std::fs;
use std::path::Path;

const ALLOWED: &[&str] = &["bin/fleet-smoke-herdr.rs"];

const ADAPTER_PATHS: &[&str] = &["crate::herdr", "fleet::herdr"];

const ADAPTER_MODULES: &[&str] = &["herdr::", "hc::"];
const ADAPTER_IDENTS: &[&str] = &["herdr", "hc"];

fn is_ident_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn qualified_tails<'a>(code: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> {
    code.match_indices(prefix).filter_map(|(start, name)| {
        if code[..start].ends_with(is_ident_char) {
            return None;
        }
        code[start + name.len()..]
            .trim_start()
            .strip_prefix("::")
            .map(str::trim_start)
    })
}

fn find_brace_group(after_brace: &str) -> &str {
    let mut depth = 1usize;
    let mut end = after_brace.len();
    for (idx, ch) in after_brace.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = idx;
                    break;
                }
            }
            _ => {}
        }
    }
    &after_brace[..end]
}

fn collect_as_aliases(haystack: &str, target: &str, aliases: &mut Vec<String>) -> bool {
    let mut added = false;
    let mut search = haystack;
    while let Some(pos) = search.find(target) {
        let before_ok = !search[..pos].ends_with(is_ident_char);
        let after = &search[pos + target.len()..];
        let after_ok = !after.starts_with(is_ident_char);
        if before_ok && after_ok {
            let trimmed = after.trim_start();
            if let Some(rest) = trimmed.strip_prefix("as")
                && !rest.starts_with(is_ident_char)
            {
                let alias = rest.trim_start();
                let alias = alias.strip_prefix("r#").unwrap_or(alias);
                let ident: String = alias.chars().take_while(|ch| is_ident_char(*ch)).collect();
                if !ident.is_empty() && !aliases.contains(&ident) {
                    aliases.push(ident);
                    added = true;
                }
            }
        }
        search = &search[pos + target.len()..];
    }
    added
}

fn collect_runtime_aliases(code: &str) -> Vec<String> {
    let mut aliases = vec!["runtime".to_string()];
    loop {
        let mut added = false;
        let current = aliases.clone();
        for name in &current {
            if collect_as_aliases(code, name, &mut aliases) {
                added = true;
            }
            for tail in qualified_tails(code, name) {
                if let Some(group) = tail.strip_prefix('{') {
                    added |= collect_group_aliases(find_brace_group(group), &mut aliases);
                }
            }
        }
        if !added {
            break;
        }
    }
    aliases
}

fn imports_adapter(path: &str) -> bool {
    let path = path.trim_start();
    let path = path.strip_prefix("r#").unwrap_or(path);
    let name = path.split(|ch| !is_ident_char(ch)).next().unwrap_or("");
    path.starts_with('*') || ADAPTER_IDENTS.contains(&name)
}

fn group_members(group: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    group
        .split(move |ch| match ch {
            '{' => {
                depth += 1;
                false
            }
            '}' => {
                depth = depth.saturating_sub(1);
                false
            }
            ',' => depth == 0,
            _ => false,
        })
        .map(str::trim_start)
}

fn collect_group_aliases(group: &str, aliases: &mut Vec<String>) -> bool {
    let mut added = false;
    for member in group_members(group) {
        if let Some(group) = member.strip_prefix('{') {
            added |= collect_group_aliases(find_brace_group(group), aliases);
        } else if member.split(|ch| !is_ident_char(ch)).next() == Some("self") {
            added |= collect_as_aliases(member, "self", aliases);
        }
    }
    added
}

fn group_imports_adapter(group: &str) -> bool {
    group_members(group).any(|member| match member.strip_prefix('{') {
        Some(group) => group_imports_adapter(find_brace_group(group)),
        None => imports_adapter(member),
    })
}

fn runtime_group_names_adapter(code: &str) -> bool {
    collect_runtime_aliases(code).into_iter().any(|name| {
        qualified_tails(code, &name).any(|tail| match tail.strip_prefix('{') {
            Some(group) => group_imports_adapter(find_brace_group(group)),
            None => imports_adapter(tail),
        })
    })
}

fn names_adapter(line: &str) -> bool {
    ADAPTER_PATHS.iter().any(|path| line.contains(path))
        || ADAPTER_MODULES.iter().any(|module| {
            line.match_indices(module)
                .any(|(index, _)| !line[..index].ends_with(is_ident_char))
        })
}

fn after_block_comment(mut comment: &str) -> &str {
    let mut depth = 1;
    while let Some(index) = comment.find(['/', '*']) {
        let rest = &comment[index..];
        if let Some(after) = rest.strip_prefix("/*") {
            depth += 1;
            comment = after;
        } else if let Some(after) = rest.strip_prefix("*/") {
            depth -= 1;
            if depth == 0 {
                return after;
            }
            comment = after;
        } else {
            comment = &rest[1..];
        }
    }
    ""
}

fn string_literal_len(source: &str) -> Option<usize> {
    if let Some(quoted) = source.strip_prefix('"') {
        let mut escaped = false;
        for (index, ch) in quoted.char_indices() {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                return Some(index + 2);
            }
        }
        return Some(source.len());
    }
    let raw = source.strip_prefix('r')?;
    let hashes = raw.bytes().take_while(|&byte| byte == b'#').count();
    let contents = raw[hashes..].strip_prefix('"')?;
    let delimiter = format!("\"{}", "#".repeat(hashes));
    Some(
        contents
            .find(&delimiter)
            .map_or(source.len(), |index| hashes + 2 + index + delimiter.len()),
    )
}

fn char_literal_len(source: &str) -> Option<usize> {
    let quoted = source.strip_prefix('\'')?;
    let first = quoted.chars().next()?;
    let remainder = if let Some(escape) = quoted.strip_prefix('\\') {
        match escape.chars().next()? {
            'x' => escape.get(3..)?,
            'u' => &escape[escape.find('}')? + 1..],
            ch => &escape[ch.len_utf8()..],
        }
    } else {
        &quoted[first.len_utf8()..]
    };
    remainder
        .strip_prefix('\'')
        .map(|after| source.len() - after.len())
}

fn without_comments_and_literals(mut source: &str) -> String {
    let mut code = String::with_capacity(source.len());
    while let Some(index) = source.find(['/', '"', '\'', 'r']) {
        code.push_str(&source[..index]);
        source = &source[index..];
        if let Some(comment) = source.strip_prefix("//") {
            source = comment.find('\n').map_or("", |index| &comment[index..]);
        } else if let Some(comment) = source.strip_prefix("/*") {
            source = after_block_comment(comment);
        } else if let Some(len) = string_literal_len(source).or_else(|| char_literal_len(source)) {
            source = &source[len..];
        } else {
            code.push(char::from(source.as_bytes()[0]));
            source = &source[1..];
            continue;
        }
        code.push(' ');
    }
    code.push_str(source);
    code
}

fn references_adapter(source: &str) -> bool {
    let code = without_comments_and_literals(source);
    code.lines().any(names_adapter) || runtime_group_names_adapter(&code)
}

fn collect_adapter_references(root: &Path, dir: &Path, references: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let path = entry.expect("read source directory entry").path();
        if path == root.join("runtime") {
            continue;
        }
        if path.is_dir() {
            collect_adapter_references(root, &path, references);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            if references_adapter(&source) {
                let relative = path.strip_prefix(root).expect("source file under root");
                references.push(relative.to_str().expect("UTF-8 source path").to_owned());
            }
        }
    }
}

#[test]
fn grouped_imports_count_and_comments_do_not() {
    assert!(references_adapter(
        "use crate::{herdr::notifications::install};"
    ));
    assert!(references_adapter(
        "use crate::{config, runtime::{hc::Hc}};"
    ));
    assert!(!references_adapter(
        "// Use the runtime port instead of crate::herdr."
    ));
    assert!(!references_adapter("//! Read by `herdr::cli`."));
    assert!(!references_adapter(
        "/* Use the runtime port instead of crate::herdr. */"
    ));
    assert!(!references_adapter("/*\n crate::herdr\n*/"));
    assert!(references_adapter("/* note */\nuse crate::herdr;"));
    assert!(references_adapter("/* legacy */ use crate::herdr;"));
    assert!(references_adapter("/*\n legacy\n*/ use crate::herdr;"));
    assert!(!references_adapter("/* a */ /* crate::herdr */"));
    assert!(!references_adapter(
        "/* notes /* old */ use crate::herdr; */"
    ));
    assert!(references_adapter("/* a /* b */ */ use crate::herdr;"));
    assert!(!references_adapter("let myherdr::x = 1;"));
    assert!(references_adapter("use crate::runtime::{hc as pane_host};"));
    assert!(references_adapter(
        "use crate::runtime::{\n    PaneRuntime,\n    herdr,\n};"
    ));
    assert!(!references_adapter(
        "use crate::runtime::{PaneRuntime, Capabilities};"
    ));
    assert!(!references_adapter(
        "use crate::runtime::{my_hc, herdr_like};"
    ));
    assert!(references_adapter(
        "use crate::runtime as pane_runtime;\nuse pane_runtime::{hc as pane_host};"
    ));
    assert!(references_adapter(
        "use crate::runtime as pane_runtime;\nuse pane_runtime::hc::Hc;"
    ));
    assert!(!references_adapter(
        "use crate::runtime as pane_runtime;\nuse pane_runtime::{PaneRuntime, Capabilities};"
    ));
    assert!(references_adapter(
        "use crate::runtime::{self as pane_runtime, PaneRuntime};\nuse pane_runtime::{PaneRuntime as Port, hc as pane_host};"
    ));
    assert!(!references_adapter(
        "use crate::runtime::{self as pane_runtime, PaneRuntime};\nuse pane_runtime::{Capabilities};"
    ));
}

#[test]
fn grouped_imports_allow_whitespace_before_the_group() {
    assert!(references_adapter(
        "use crate::runtime:: {hc as pane_host};"
    ));
    assert!(references_adapter(
        "use crate::runtime:: {self as port, Capabilities};\nuse port:: {herdr};"
    ));
}

#[test]
fn an_import_alias_does_not_change_the_imported_module() {
    assert!(!references_adapter(
        "use crate::runtime::{PaneRuntime as hc, Capabilities as herdr};"
    ));
}

#[test]
fn runtime_globs_import_adapters() {
    assert!(references_adapter("use crate::runtime::*;"));
    assert!(references_adapter("use crate::runtime::{PaneRuntime, *};"));
    assert!(!references_adapter("use crate::runtime::{code::*};"));
}

#[test]
fn a_nested_self_alias_names_its_own_module() {
    assert!(!references_adapter(
        "use crate::runtime::{code::{self as errors}}; use errors::*;"
    ));
}

#[test]
fn recognizes_raw_identifiers_in_runtime_aliases() {
    assert!(references_adapter(
        "use crate::runtime as r#port; use port::{hc};"
    ));
    assert!(references_adapter(
        "use crate::runtime::{self as r#port}; use r#port::{herdr};"
    ));
}

#[test]
fn inline_comments_are_whitespace_in_imports() {
    assert!(references_adapter(
        "use crate::runtime::{/* pane backend */ hc};"
    ));
    assert!(references_adapter(
        "use crate::runtime::/* outer /* nested */ */ { // member\n herdr };"
    ));
    assert!(!references_adapter(
        "use crate::runtime::{PaneRuntime /* hc */}; // use crate::runtime::hc;"
    ));
}

#[test]
fn string_literals_do_not_supply_or_hide_imports() {
    assert!(references_adapter(
        r#"const MARKER: &str = "/*"; use crate::runtime::{hc};"#
    ));
    assert!(!references_adapter(
        r##"const EXAMPLE: &str = r#"use crate::runtime::{hc};"#;"##
    ));
}

#[test]
fn direct_adapter_references_only_exist_in_allowed_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut references = Vec::new();
    collect_adapter_references(&root, &root, &mut references);
    references.sort();

    let unexpected: Vec<_> = references
        .iter()
        .filter(|path| !ALLOWED.contains(&path.as_str()))
        .collect();
    let stale: Vec<_> = ALLOWED
        .iter()
        .filter(|&&path| {
            references
                .binary_search_by(|entry| entry.as_str().cmp(path))
                .is_err()
        })
        .collect();
    assert!(
        unexpected.is_empty() && stale.is_empty(),
        "Route new adapter references through the runtime port: {unexpected:?}. \
         Remove stale exceptions from ALLOWED: {stale:?}."
    );
}

const JOURNALED_TABLES: &[&str] = &[
    "sessions",
    "ticks",
    "wakes",
    "questions",
    "ci_steps",
    "relays",
    "source_events",
];

fn is_name_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn enclosing_fn(code: &str, at: usize) -> String {
    let head = &code[..at];
    let start = head
        .rmatch_indices("fn ")
        .find(|(index, _)| !head[..*index].ends_with(is_name_char))
        .map_or(0, |(index, _)| index + 3);
    code[start..]
        .chars()
        .take_while(|&character| is_name_char(character))
        .collect()
}

/// `file::function::table` of each SQL write to a journaled table.
fn journaled_writes(root: &Path, dir: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let path = entry.expect("read source directory entry").path();
        if path.is_dir() {
            journaled_writes(root, &path, found);
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        let skipped = source
            .find("pub const SCHEMA_VERSION")
            .filter(|_| {
                path.ends_with("storage/db.rs") || path.ends_with("storage/db/migrations.rs")
            })
            .unwrap_or(0);
        let relative = path.strip_prefix(root).expect("under root");
        let relative = relative.to_str().expect("UTF-8 path");
        for table in JOURNALED_TABLES {
            for verb in ["INTO", "UPDATE", "DELETE FROM"] {
                let pattern = format!("{verb} {table}");
                for (index, _) in source.match_indices(&pattern) {
                    let after = source[index + pattern.len()..].chars().next();
                    if index < skipped || after.is_some_and(is_name_char) {
                        continue;
                    }
                    let name = enclosing_fn(&source, index);
                    found.push(format!("{relative}::{name}::{table}"));
                }
            }
        }
    }
}

/// Writes that carry a `journal_in` hook, in the function named.
const JOURNAL_HOOKED: &[&str] = &[
    "storage/ahead.rs::record_ahead::source_events",
    "storage/db/ticks.rs::advance_schedule::ticks",
    "storage/db/events.rs::admit_event_tick::ticks",
    "storage/db/runs_sessions.rs::begin_labeled_session::sessions",
    "storage/db/runs_sessions.rs::end_session::sessions",
    "storage/db/ticks.rs::end_tick::ticks",
    "storage/db/wakes.rs::finish_wake::ci_steps",
    "storage/db.rs::hand_over_in::wakes",
    "storage/db.rs::record_question_in::questions",
    "storage/db/questions.rs::ask_question::questions",
    "storage/db.rs::write_answer::questions",
    "storage/db/wakes.rs::record_wakes::wakes",
    "storage/db/wakes.rs::sleep_interrupted::wakes",
    "storage/db/wakes.rs::drop_wake::wakes",
    "storage/db/ci_recovery.rs::push_step::ci_steps",
    "storage/db/relays.rs::put_relay_in::relays",
    "storage/db/relays.rs::create_relay::relays",
    "storage/routing.rs::record_source_event::source_events",
];

/// Writes the journal leaves out on purpose: withdrawals, retention deletes,
/// re-dates, delivery stamps, state or column updates that no event reads, and
/// the question inserts that `record_question_in` journals itself.
const JOURNAL_EXEMPT: &[&str] = &[
    "storage/db/events.rs::admit_event_tick::questions",
    "storage/db/runs_sessions.rs::claim_session_runtime::sessions",
    "storage/db/runs_sessions.rs::clear_handoff_ask::sessions",
    "storage/db.rs::escalate_in::questions",
    "storage/db/wakes.rs::finish_wake::questions",
    "storage/db/wakes.rs::finish_wake::wakes",
    "storage/db/questions.rs::mark_decider::questions",
    "storage/db/questions.rs::mark_delivered::questions",
    "storage/db/threads.rs::prune::questions",
    "storage/db/threads.rs::prune::sessions",
    "storage/db/threads.rs::prune::ticks",
    "storage/db/questions.rs::remind_plan_questions::questions",
    "storage/db/threads.rs::resolve_thread::questions",
    "storage/db/runs_sessions.rs::set_handoff_ask::sessions",
    "storage/db/runs_sessions.rs::set_session_args::sessions",
    "storage/db/runs_sessions.rs::set_session_ask::sessions",
    "storage/db/runs_sessions.rs::set_session_pane::sessions",
    "storage/db/runs_sessions.rs::set_session_process::sessions",
    "storage/db/wakes.rs::stamp_wake_head::wakes",
    "storage/db/wakes.rs::touch_wake::wakes",
    "storage/db/wakes.rs::wake_session::wakes",
    "storage/db/questions.rs::withdraw_question::questions",
    "storage/db/relays.rs::ask_owner::questions",
    "storage/db/relays.rs::relay_author::relays",
    "storage/db/relays.rs::relay_verdict::relays",
    "storage/db/relays.rs::withdraw_relay_questions_in::questions",
    "storage/db/thread_prune.rs::delete_thread_rows::wakes",
    "storage/db/thread_prune.rs::prune_threads::sessions",
    "storage/routing.rs::claim_source_event::source_events",
    "storage/routing.rs::finish_source_event::source_events",
    "storage/routing.rs::interrupt_source_events::source_events",
];

#[test]
fn every_write_to_a_journaled_table_is_hooked_or_exempt() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    journaled_writes(&root, &root, &mut found);
    found.sort();
    found.dedup();
    let unknown: Vec<_> = found
        .iter()
        .filter(|write| {
            !JOURNAL_HOOKED.contains(&write.as_str()) && !JOURNAL_EXEMPT.contains(&write.as_str())
        })
        .collect();
    let stale: Vec<_> = JOURNAL_HOOKED
        .iter()
        .chain(JOURNAL_EXEMPT)
        .filter(|write| !found.iter().any(|entry| entry == *write))
        .collect();
    assert!(
        unknown.is_empty() && stale.is_empty(),
        "Journal a new write path with `journal_in` in its transaction, or list it as exempt \
         with its reason: {unknown:?}. Remove stale entries: {stale:?}."
    );
}

#[test]
fn every_hooked_function_calls_a_journal_helper() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for write in JOURNAL_HOOKED {
        let mut parts = write.split("::");
        let (file, name) = (parts.next().expect("file"), parts.next().expect("fn"));
        let source = fs::read_to_string(root.join(file)).expect("read source");
        let start = source
            .find(&format!("fn {name}("))
            .unwrap_or_else(|| panic!("{write}: no function"));
        let body = &source[start..];
        let end = body[3..]
            .find("\n    pub fn ")
            .map_or(body.len(), |end| end + 3);
        let end = body[3..end].find("\nfn ").map_or(end, |next| next + 3);
        assert!(
            body[..end].contains("journal::journal_") || body[..end].contains("journal_in("),
            "{write} does not journal"
        );
    }
}

#[test]
fn only_exchange_agents_read_the_pane_profile() {
    fn check(dir: &Path, root: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                check(&path, root);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let relative = path.strip_prefix(root).unwrap();
                if ["config/schema.rs", "config/load.rs"]
                    .iter()
                    .any(|file| relative == Path::new(file))
                {
                    continue;
                }
                let source = fs::read_to_string(&path).unwrap();
                let production = source
                    .split_once("#[cfg(test)]\nmod tests")
                    .map_or(source.as_str(), |(code, _)| code);
                let code = without_comments_and_literals(production);
                let mut allowed = 0;
                if relative == Path::new("daemon/daemon.rs") {
                    let resolver = code.split_once("fn exchange_agent_profile(").unwrap().1;
                    let body = find_brace_group(resolver.split_once('{').unwrap().1);
                    allowed = body.matches(".pane_profile").count();
                    assert_eq!(allowed, 1);
                }
                assert_eq!(
                    code.matches(".pane_profile").count(),
                    allowed,
                    "{} read the pane profile outside the exchange resolver",
                    relative.display()
                );
            }
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    check(&root, &root);
}

const DAEMON_FREE_LAYERS: &[&str] = &[
    "runtime",
    "storage",
    "config",
    "harness",
    "peer",
    "host",
    "platform",
    "sources",
    "tools",
    "exec.rs",
    "health.rs",
    "schedule.rs",
    "paths.rs",
    "ids.rs",
    "json.rs",
    "time.rs",
    "errno.rs",
    "args.rs",
];

fn names_daemon_module(code: &str, prefix: &str) -> bool {
    qualified_tails(code, prefix).any(|tail| {
        let starts_with_daemon = |member: &str| {
            member
                .strip_prefix("daemon")
                .is_some_and(|rest| !rest.starts_with(is_ident_char))
        };
        match tail.strip_prefix('{') {
            Some(group) => group_members(find_brace_group(group)).any(starts_with_daemon),
            None => starts_with_daemon(tail),
        }
    })
}

fn references_daemon(source: &str) -> bool {
    let code = without_comments_and_literals(source);
    ["crate", "fleet", "super", "self"]
        .iter()
        .any(|prefix| names_daemon_module(&code, prefix))
}

fn collect_daemon_references(path: &Path, references: &mut Vec<String>) {
    if path.is_dir() {
        for entry in
            fs::read_dir(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        {
            collect_daemon_references(
                &entry.expect("read source directory entry").path(),
                references,
            );
        }
    } else if path.extension().is_some_and(|extension| extension == "rs") {
        let source = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        if references_daemon(&source) {
            references.push(path.display().to_string());
        }
    }
}

#[test]
fn daemon_references_are_recognized_in_every_import_shape() {
    assert!(references_daemon("use crate::daemon::daemon::shell_quote;"));
    assert!(references_daemon("use crate::{daemon, exec};"));
    assert!(references_daemon(
        "use crate::{exec, daemon::proposals::MEMORY_TOOL};"
    ));
    assert!(references_daemon("use crate::daemon as d;"));
    assert!(references_daemon("fn f() { fleet::daemon::run(); }"));
    assert!(!references_daemon(
        "// use crate::daemon::x;\nuse crate::exec;"
    ));
    assert!(!references_daemon("let note = \"crate::daemon::x\";"));
    assert!(!references_daemon(
        "use crate::daemons::x; use crate::exec::daemon_name;"
    ));
    assert!(!references_daemon(
        "let id = snapshot.daemon; use crate::{exec, storage};"
    ));
}

#[test]
fn lower_layers_do_not_reference_the_daemon() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut references = Vec::new();
    for layer in DAEMON_FREE_LAYERS {
        assert!(root.join(layer).exists(), "missing layer {layer}");
        collect_daemon_references(&root.join(layer), &mut references);
    }
    assert!(
        references.is_empty(),
        "lower layers must not reference the daemon module: {references:?}"
    );
}
