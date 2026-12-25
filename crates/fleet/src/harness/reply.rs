//! Reads the shell commands that answer a private message. The shell takes many
//! shapes: Fleet knows a few of them, and says so of any other.

use regex::{Captures, Regex};
use std::str::Split;
use std::sync::LazyLock;

/// The command that reads a private message, and answers it.
pub const INBOX: &str = "fleet inbox";

/// What the shell does with an answer that its command holds.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply<'a> {
    /// It gives all of it to Fleet and runs none of it.
    Whole,
    /// It runs a part of it. This is the closing word.
    Cut(&'a str),
    /// Fleet cannot tell.
    Unclear,
}

/// A text that stands under its command, up to its closing word.
struct Text<'a> {
    end: &'a str,
    closed: bool,
    /// The shell finds a command, a variable or lines to join in it.
    expands: bool,
    /// It holds an answer, which another shell cuts when it runs this text.
    answers: bool,
}

/// A part of a line that ends with it: its quotes close, and nothing in it runs
/// or opens a text. `but` are more characters to leave out of it.
fn plain(but: &str) -> String {
    format!(r#"(?:[^'"`\\$()<{but}]|\$\w|'[^']*'|"(?:[^"`\\$]|\$\w)*")*"#)
}

static PLAIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^{}$", plain(""))).expect("valid pattern"));

/// A line that opens one text. A `#` before it can make it a comment.
static OPENS: LazyLock<Regex> = LazyLock::new(|| {
    let end = r#"(?:'([\w-]+)'|"([\w-]+)"|([\w-]+))"#;
    let (before, after) = (plain("#"), plain(""));
    let pattern = format!(r"^({before})<<(-?)[ \t]*{end}(?:([ \t;&|>]{after}))?$");
    Regex::new(&pattern).expect("valid pattern")
});

/// A command that copies its text, and gives it to no other one.
static COPIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[ \t]*cat\b[^;&|]*$").expect("valid pattern"));

/// Extracts the unquoted command word, whether it was a single double-quoted token,
/// and trailing arguments from a command segment, skipping any leading `KEY=VAL` assignments.
fn first_word(part: &str) -> Option<(String, bool, &str)> {
    let mut s = part.trim_start();
    while !s.is_empty() {
        let mut word = String::new();
        let mut quote = None;
        let mut end = s.len();
        for (i, ch) in s.char_indices() {
            match quote {
                Some(q) if ch == q => quote = None,
                Some(_) => word.push(ch),
                None if ch == '\'' || ch == '"' => quote = Some(ch),
                None if ch.is_ascii_whitespace() => {
                    end = i;
                    break;
                }
                None => word.push(ch),
            }
        }
        let raw = &s[..end];
        let rest = &s[end..];
        if let Some(eq) = word.find('=')
            && eq > 0
            && word[..eq]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            s = rest.trim_start();
            continue;
        }
        let quoted_only = raw.starts_with('"')
            && raw.ends_with('"')
            && raw.len() >= 2
            && !raw[1..raw.len() - 1].contains('"');
        return Some((word, quoted_only, rest));
    }
    None
}

/// Whether `part` actually invokes `fleet inbox` (or `.../fleet inbox` / `"$FLEET" inbox`),
/// ignoring leading `KEY=VAL` assignments and flags before `inbox`, rather than running
/// another command (such as `bash -s fleet inbox`) or an unquoted variable expansion
/// (such as `$FLEET` which undergoes word splitting).
fn runs_inbox(part: &str) -> bool {
    let Some((cmd, quoted_only, rest)) = first_word(part) else {
        return false;
    };
    if !(cmd == "fleet" || cmd.ends_with("/fleet") || (cmd == "$FLEET" && quoted_only)) {
        return false;
    }
    let w = words(rest);
    for tok in w.split_whitespace() {
        if tok == "inbox" {
            return true;
        }
        if !tok.starts_with('-') {
            return false;
        }
    }
    false
}

/// A command with one blank between its words and without their quotes, which
/// change nothing of the program that the shell runs.
pub fn words(command: &str) -> String {
    static BLANKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[ \t]+").expect("valid pattern"));
    let bare = command
        .replace("\\\n", "")
        .replace(['\'', '"', '\\', '$'], "");
    BLANKS.replace_all(&bare, " ").into_owned()
}

/// Whether a line of `text` answers a message, by the name of the command or
/// by another one, with words that come through the shell and not from a file.
fn answers(text: &str) -> bool {
    static OTHER_NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\binbox\b.*--file\b").expect("valid pattern"));
    words(text).lines().any(|line| {
        (line.contains(INBOX) || OTHER_NAME.is_match(line))
            && ["<<", "<(", "=(", "/dev/stdin", "/fd/"]
                .iter()
                .any(|shell| line.contains(shell))
    })
}

fn text_under<'a>(opened: &Captures<'a>, lines: &mut Split<'a, char>) -> Option<Text<'a>> {
    let quoted = opened.get(3).or(opened.get(4));
    let end = quoted.or(opened.get(5))?.as_str();
    let tabs = &opened[2] == "-";
    let mut text = Vec::new();
    let closed = lines.any(|line| {
        text.push(line);
        end == if tabs {
            line.trim_start_matches('\t')
        } else {
            line
        }
    });
    let expands = |line: &&str| line.contains(['$', '`']) || line.ends_with('\\');
    Some(Text {
        end,
        closed,
        expands: quoted.is_none() && text.iter().any(expands),
        answers: answers(&text.join("\n")),
    })
}

/// Finds the answer in a command, past the texts of the other ones. None when
/// no answer comes through the shell. It stops at the first line that Fleet
/// does not know: the shell can read the ones under it as a part of that line.
pub fn reply(command: &str) -> Option<Reply<'_>> {
    let mut lines = command.split('\n');
    loop {
        // Cloned before advancing so fallback inspects the current line too
        // (e.g. commented openers or `echo ... | fleet inbox ...` pipelines).
        let mut rest = lines.clone();
        let line = lines.next()?;
        if let Some(opened) = OPENS.captures(line) {
            let before = opened.get(1).map_or("", |m| m.as_str());
            let after = opened.get(6).map_or("", |m| m.as_str());
            // Only treat a heredoc opener as safe when the command receiving `<<` is itself
            // `fleet inbox` (no pipe feeding it, though `cd ... && fleet inbox` is allowed),
            // or a single `cat <<... | fleet inbox` pipeline. Otherwise (e.g.
            // `bash <<'A' | fleet inbox ...` or `bash -s fleet inbox <<'A'`), classify Unclear.
            let receiver = before.rsplit([';', '&']).next().unwrap_or(before);
            let piped_to_inbox = after.matches('|').count() == 1
                && !after.contains([';', '&'])
                && after
                    .split_once('|')
                    .is_some_and(|(_, rhs)| runs_inbox(rhs));
            let safe_inbox_opener = (runs_inbox(receiver) && !receiver.contains('|'))
                || (COPIES.is_match(before) && piped_to_inbox);
            if answers(line) && !safe_inbox_opener {
                return Some(Reply::Unclear);
            }
            rest = lines.clone();
            let text = text_under(&opened, &mut lines)?;
            if safe_inbox_opener {
                let more = lines.any(|line| !line.trim().is_empty());
                return Some(match text {
                    Text { closed: false, .. } => Reply::Unclear,
                    Text { end, expands, .. } if expands || more => Reply::Cut(end),
                    _ => Reply::Whole,
                });
            }
            if !text.expands && (!text.answers || COPIES.is_match(line)) {
                continue;
            }
        } else if PLAIN.is_match(line) && !answers(line) {
            continue;
        }
        let rest: Vec<_> = rest.collect();
        return answers(&rest.join("\n")).then_some(Reply::Unclear);
    }
}
