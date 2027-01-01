//! What the owner expects of a change, in two sentences that its order is started
//! with: one result to see, and one thing that must not change (ADR 0065). They
//! hold nothing back. The review of a version says of each whether that version
//! shows it, and the word of its author never does.

use super::review::{Axis, complete, table};
use super::workflow::{MAX_LINE_CHARS, is_line};
use super::{last, look::Pull};
use crate::daemon::asks::{Params, optional_text};
use crate::daemon::socket::{CallError, CallResult};
use crate::storage::db::{OrderFact, OrderPhase};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// A line of a file, as in `src/a.rs:3`, and no time of day.
static LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:[^\s\d]|[./]\w+):\d").expect("valid pattern"));

/// Each sentence by its name, with what it says of the change.
const SENTENCES: [(&str, &str); 2] = [
    ("expected", "what the change must show"),
    ("mustNotChange", "what must stay as it is"),
];

/// Takes the sentences out of what a start asks. A blank one is none.
pub fn taken(fields: &mut Params) -> CallResult<Params> {
    let mut taken = Params::new();
    for (name, _) in SENTENCES {
        let said = optional_text(fields, name)?.unwrap_or_default();
        fields.remove(name);
        let said = said.trim();
        if said.is_empty() {
            continue;
        }
        if !is_line(said, MAX_LINE_CHARS) {
            return Err(CallError::Range(format!(
                "{name} takes one line of up to {MAX_LINE_CHARS} characters"
            )));
        }
        taken.insert(name.into(), Value::from(said));
    }
    Ok(taken)
}

/// The sentences that an order was admitted with.
pub fn kept(facts: &[OrderFact]) -> Params {
    each(facts)
        .map(|(name, _, text)| (name.into(), Value::from(text)))
        .collect()
}

fn each(facts: &[OrderFact]) -> impl Iterator<Item = (&'static str, &'static str, &str)> {
    let admitted = facts.first();
    SENTENCES
        .into_iter()
        .filter_map(move |(name, says)| Some((name, says, admitted?.body[name].as_str()?)))
}

fn listed(facts: &[OrderFact]) -> String {
    each(facts)
        .map(|(name, says, text)| format!("\n- `{name}`, {says}: {text}"))
        .collect()
}

/// What the agent of the order reads after its task.
pub fn told(facts: &[OrderFact]) -> String {
    let listed = listed(facts);
    if listed.is_empty() {
        return listed;
    }
    format!(
        "\n\nThe owner reads this again before they merge:{listed}\nThe independent review says of each whether the change shows it, and where. Your own word proves neither: leave a test, or another trace that a reader can open."
    )
}

/// What a reviewer reads after the request.
pub fn judged(facts: &[OrderFact]) -> String {
    let listed = listed(facts);
    if listed.is_empty() {
        return listed;
    }
    format!("\n\nAs part of the request, the owner expects this of the change:{listed}")
}

/// What the Logic review, which reads each version, has to say of each sentence.
pub fn asked(facts: &[OrderFact]) -> String {
    let names: Vec<String> = each(facts).map(|(name, ..)| format!("`{name}`")).collect();
    if names.is_empty() {
        return String::new();
    }
    format!(
        "\n\nThe owner reads your answer on {} before they merge. Right after your deciding-code table, add a section `### Expectations` with the table `| Name | State | Where |`: one row for each of these names, with the name alone in its first column. State is one of three. `shown`: the change meets the sentence, and you opened the code or the test that settles it. `contradicted`: the change goes against it. `not checked`: nothing that you opened settles it. Where is the `path:line` that settles it, or what is missing. What the author says of the change, in a comment, a commit or a document, settles nothing. Then end as asked above, with your `Extra-lens`, `Verdict` and STATUS lines.",
        names.join(" and ")
    )
}

/// What the table of a report says of each sentence, and where. A name that two
/// rows have is left out. An unknown word leaves the sentence unchecked, and so does
/// a `shown` that names no line.
pub fn said(answer: &str) -> Params {
    let rows = table(answer, "expectations");
    let of = |name: &str| {
        let mut own = rows
            .iter()
            .map(|row| cells(row))
            .filter(|[first, ..]| is_word(first, name));
        let ([_, state, place], None) = (own.next()?, own.next()) else {
            return None;
        };
        let place = place.replace("\\|", "|").replace('`', "");
        let place: String = place.trim().chars().take(MAX_LINE_CHARS).collect();
        let state = match state {
            state if is_word(state, "shown") && LINE.is_match(&place) => "shown",
            state if is_word(state, "contradicted") => "contradicted",
            _ => "unchecked",
        };
        let placed = place.chars().any(char::is_alphanumeric);
        Some(json!({ "state": state, "place": placed.then_some(place) }))
    };
    SENTENCES
        .into_iter()
        .filter_map(|(name, _)| Some((name.into(), of(name)?)))
        .collect()
}

/// The three cells of a row. The last one keeps the bars that it holds.
fn cells(row: &str) -> [&str; 3] {
    let row = row.trim().trim_start_matches('|');
    let mut cells = row.strip_suffix('|').unwrap_or(row).splitn(3, '|');
    std::array::from_fn(|_| cells.next().unwrap_or_default())
}

/// Whether a cell is `word`, whatever its case and the marks that dress it.
fn is_word(cell: &str, word: &str) -> bool {
    let dress = |mark: char| mark.is_whitespace() || "*_`.".contains(mark);
    cell.trim_matches(dress).eq_ignore_ascii_case(word)
}

/// The PR can support the expectations only while Fleet knows its change.
pub(super) fn current<'a>(
    facts: &[OrderFact],
    pull: Option<&'a Pull>,
    phase: OrderPhase,
    stale: bool,
) -> Option<&'a Pull> {
    pull.filter(|pull| {
        !pull.change.is_empty()
            && last(facts, "submit").is_none_or(|fact| fact.body["change"] == pull.change.as_str())
            && match phase {
                OrderPhase::Abandoned => false,
                OrderPhase::Delivered => !pull.behind,
                _ => !stale,
            }
    })
}

/// Each sentence with what the last Logic review says of it, when that review read
/// the change of `pull`: the PR as Fleet reads it now, or as it was merged. It is
/// none for a read too old, an order given up, or a merge that brought more.
pub fn shown(facts: &[OrderFact], pull: Option<&Pull>) -> Vec<Value> {
    let read = complete(facts, Axis::Logic)
        .pop()
        .filter(|end| pull.is_some_and(|pull| end.body["change"] == pull.change.as_str()));
    each(facts)
        .map(|(name, _, text)| {
            let said = read.as_ref().map(|end| &end.body["expectations"][name]);
            json!({
                "name": name,
                "text": text,
                "state": said.and_then(|said| said["state"].as_str()).unwrap_or("unchecked"),
                "place": said.map(|said| &said["place"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::said;
    use serde_json::{Value, json};

    /// What a table with `rows` says of `expected`: its state and its place.
    fn of(rows: &str) -> Option<(String, Option<String>)> {
        let head = "| Name | State | Where |\n| --- | --- | --- |";
        let answer = format!("### Expectations\n{head}\n{rows}\n\nExtra-lens: no\nVerdict: GO");
        let found = said(&answer).get("expected").cloned()?;
        let text = |value: &Value| value.as_str().map(str::to_string);
        Some((text(&found["state"])?, text(&found["place"])))
    }

    #[test]
    fn a_table_is_read_for_what_it_says_plainly() {
        let long = "a".repeat(400);
        for (rows, state, place) in [
            (
                "| expected | shown | src/a.rs:3 |",
                "shown",
                Some("src/a.rs:3"),
            ),
            (
                "| **`expected`** | `Shown` | `src/a.rs:3` |",
                "shown",
                Some("src/a.rs:3"),
            ),
            (
                "| Expected | CONTRADICTED. | src/a.rs:3 |",
                "contradicted",
                Some("src/a.rs:3"),
            ),
            (
                "|expected|shown|a.rs:3 | then b.rs:4|",
                "shown",
                Some("a.rs:3 | then b.rs:4"),
            ),
            (
                "| expected | shown | a.rs:3 \\| b |",
                "shown",
                Some("a.rs:3 | b"),
            ),
            ("| expected | shown | a.rs:3", "shown", Some("a.rs:3")),
            ("| expected | contradicted | - |", "contradicted", None),
            ("| expected | shown | - |", "unchecked", None),
            ("| expected | shown | |", "unchecked", None),
            ("| expected | shown |", "unchecked", None),
            (
                "| expected | not checked | no test |",
                "unchecked",
                Some("no test"),
            ),
            (
                "| expected | not shown | a.rs:3 |",
                "unchecked",
                Some("a.rs:3"),
            ),
            (
                "| expected | shown or contradicted | a.rs:3 |",
                "unchecked",
                Some("a.rs:3"),
            ),
            (
                "| expected | shown? | a.rs:3 |",
                "unchecked",
                Some("a.rs:3"),
            ),
            ("| expected | shown | N/A |", "unchecked", Some("N/A")),
            (
                "| expected | shown | the test: it opens |",
                "unchecked",
                Some("the test: it opens"),
            ),
            (
                "| expected | shown | 12:30 in the recording |",
                "unchecked",
                Some("12:30 in the recording"),
            ),
            (
                "| expected | shown | install.ps1:12 |",
                "shown",
                Some("install.ps1:12"),
            ),
            ("| expected | | a.rs:3 |", "unchecked", Some("a.rs:3")),
            (
                &format!("| expected | shown | a.rs:3 {long} |"),
                "shown",
                Some(&format!("a.rs:3 {}", &long[..293])),
            ),
        ] {
            let read = of(rows).expect(rows);
            assert_eq!(
                (read.0.as_str(), read.1.as_deref()),
                (state, place),
                "{rows}"
            );
        }
    }

    #[test]
    fn a_table_says_nothing_of_a_sentence_it_does_not_name_once() {
        let shown = "| expected | shown | a.rs:3 |";
        for rows in [
            "",
            "| 1 | shown | a.rs:3 |",
            "| expected? | shown | a.rs:3 |",
            "| the page opens | shown | a.rs:3 |",
            &format!("{shown}\n{shown}"),
            &format!("{shown}\n| Expected | contradicted | b.rs:4 |"),
            &format!("\n### Notes\n{shown}"),
        ] {
            assert_eq!(of(rows), None, "{rows}");
        }
        for answer in [
            "",
            "Verdict: GO",
            shown,
            "### Attack tests\n| a |\n| - |\n| expected | shown | a:3 |",
        ] {
            assert!(said(answer).is_empty(), "{answer}");
        }
    }

    #[test]
    fn each_sentence_is_read_from_its_own_row() {
        let answer = "**Expectations**\n\n| Name | State | Where |\n|---|---|---|\n| mustNotChange | contradicted | b.rs:9 |\n| other | shown | c.rs:1 |\n| expected | shown | a.rs:3 |\n";
        let read = json!({
            "expected": {"state": "shown", "place": "a.rs:3"},
            "mustNotChange": {"state": "contradicted", "place": "b.rs:9"},
        });
        assert_eq!(Value::Object(said(answer)), read);
    }
}
