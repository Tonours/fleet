use crate::config::schema::ProjectSpec;
use regex::Regex;
use std::sync::LazyLock;

pub const SLUG_MAX: usize = 30;
const POLITE: [&str; 4] = ["stp", "svp", "please", "pls"];
const VERBS: [&str; 18] = [
    "lance", "lancer", "lances", "lancez", "fais", "faire", "refais", "refaire", "relance",
    "relancer", "passe", "passer", "run", "start", "launch", "trigger", "kick", "do",
];
const NEGATIONS: [&str; 6] = ["ne", "n", "not", "don", "dont", "no"];
const NOUNISH: [&str; 36] = [
    "la", "le", "l", "les", "un", "une", "ta", "ma", "sa", "ton", "mon", "son", "tes", "mes",
    "ses", "cette", "ce", "cet", "ces", "de", "du", "des", "d", "été", "est", "déjà", "the", "a",
    "an", "this", "that", "my", "your", "his", "is", "was",
];
const FILLER: [&str; 3] = ["pr", "ticket", "bug"];
const INVESTIGATE: [&str; 10] = [
    "investig", "enquêt", "enquet", "creus", "debug", "débug", "debog", "débog", "analy", "diagnos",
];
const LOOK: [&str; 14] = [
    "regarde",
    "regarder",
    "regardes",
    "check",
    "checke",
    "checker",
    "vérifie",
    "vérifier",
    "verifie",
    "verifier",
    "trouve",
    "trouver",
    "find",
    "figure",
];
const WHY: [&str; 5] = ["pourquoi", "why", "cause", "origine", "raison"];

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<([^<>|\s]+)(?:\|[^<>]*)?>|(https://[^\s<>]+)").expect("valid pattern")
});
static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)```.*?```|`[^`]*`|"[^"]*"|“[^”]*”|«[^»]*»|(?m:^[ \t]*(?:>|&gt;)[^\n]*$)"#)
        .expect("valid pattern")
});
// A PR link names its PR in the path: only the PR's own tabs may follow, so
// `/pull/7/../8` is no link at all.
static PULL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^https://github\.com/([A-Za-z0-9][A-Za-z0-9-]*)/([A-Za-z0-9_.-]*[A-Za-z0-9_-][A-Za-z0-9_.-]*)/pull/([0-9]{1,18})(?:/(?:files|commits|checks|changes)(?:/[0-9a-f]{7,40})?)?/?(?:[?#].*)?$",
    )
    .expect("valid pattern")
});
static REPO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/([A-Za-z0-9][A-Za-z0-9-]*)/([A-Za-z0-9_.-]*?[A-Za-z0-9_-][A-Za-z0-9_.-]*?)(?:\.git)?(?:[/?#].*)?$")
        .expect("valid pattern")
});
static TICKET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([A-Za-z][A-Za-z0-9]{0,9})-([0-9]{1,9})\b").expect("valid pattern")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Review,
    Investigate,
}

pub fn polite(word: &str) -> bool {
    let word = word.trim_matches(|c: char| c.is_ascii_punctuation());
    word.is_empty()
        || POLITE
            .iter()
            .any(|polite| word.eq_ignore_ascii_case(polite))
}

fn hrefs(text: &str) -> Vec<&str> {
    LINK.captures_iter(text)
        .filter_map(|found| found.get(1).or_else(|| found.get(2)))
        .map(|found| found.as_str().trim_end_matches(['.', ',', ')', ';', ':']))
        .collect()
}

fn words(text: &str) -> Vec<String> {
    LINK.replace_all(text, " ")
        .to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '\'' || c == '’')
        .flat_map(|word| word.strip_prefix("re-").unwrap_or(word).split('-'))
        .map(|word| {
            word.trim_matches(|c: char| c.is_ascii_punctuation())
                .to_string()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

fn participle(word: &str) -> bool {
    ["é", "ée", "és", "ées", "ed"]
        .iter()
        .any(|end| word.ends_with(end))
}

fn reviews(word: &str) -> bool {
    word == "council" || (word.starts_with("review") && !participle(word))
}

fn investigates(words: &[String], at: usize) -> bool {
    let word = words[at].as_str();
    let next = |n: usize| words.get(at + n).map(String::as_str);
    (INVESTIGATE.iter().any(|stem| word.starts_with(stem))
        && !participle(word)
        && !word.starts_with("analytic"))
        || word == "dig"
        || (word == "look" && next(1) == Some("into"))
        || (word == "root" && next(1) == Some("cause"))
        || (LOOK.contains(&word)
            && (1..=4).any(|n| {
                next(n).is_some_and(|near| {
                    WHY.contains(&near) || (near == "où" && next(n - 1) == Some("d"))
                })
            }))
}

fn negated(words: &[String], at: usize) -> bool {
    words[at.saturating_sub(2)..at]
        .iter()
        .any(|word| NEGATIONS.contains(&word.as_str()))
        || words
            .get(at + 1)
            .is_some_and(|word| word == "pas" || word == "not")
}

fn asked(words: &[String], at: usize, bare: bool) -> bool {
    if negated(words, at) {
        return false;
    }
    let from = at.saturating_sub(3);
    at == 0
        || !NOUNISH.contains(&words[at - 1].as_str())
        || bare
        || words[from..at]
            .iter()
            .enumerate()
            .any(|(n, word)| VERBS.contains(&word.as_str()) && !negated(words, from + n))
}

pub fn intent(text: &str, in_thread: bool) -> Option<Intent> {
    let words = words(&QUOTED.replace_all(&LINK.replace_all(text, " "), " "));
    if words.first().is_some_and(|word| word == "fleet:review") {
        return Some(Intent::Review);
    }
    let linked = hrefs(text).iter().any(|href| href.starts_with("https://"));
    let only = |trigger: &dyn Fn(usize) -> bool| {
        words.iter().enumerate().all(|(at, word)| {
            trigger(at)
                || polite(word)
                || NOUNISH.contains(&word.as_str())
                || FILLER.contains(&word.as_str())
        })
    };
    let review = |at: usize| reviews(&words[at]);
    let investigate = |at: usize| investigates(&words, at);
    let lone = words.iter().all(|word| reviews(word) || polite(word));
    if (linked || !lone)
        && (0..words.len()).any(|at| review(at) && asked(&words, at, linked && only(&review)))
    {
        return Some(Intent::Review);
    }
    (in_thread
        && (0..words.len()).any(|at| investigate(at) && asked(&words, at, only(&investigate))))
    .then_some(Intent::Investigate)
}

pub fn pr_links(text: &str) -> Vec<(String, i64)> {
    hrefs(text)
        .into_iter()
        .filter_map(|href| {
            let found = PULL.captures(href)?;
            let number = found[3].parse::<i64>().ok().filter(|n| *n > 0)?;
            Some((format!("{}/{}", &found[1], &found[2]), number))
        })
        .collect()
}

/// One GitHub pull request URL, matched as the whole text.
pub fn pr_link(url: &str) -> Option<(String, i64)> {
    let found = PULL.captures(url)?;
    let number = found[3].parse::<i64>().ok().filter(|n| *n > 0)?;
    Some((format!("{}/{}", &found[1], &found[2]), number))
}

/// The PR of a message that is nothing but one PR link, as typed or as Slack
/// wraps it (`<url>` or `<url|label>`).
pub fn lone_pr_link(text: &str) -> Option<(String, i64)> {
    let text = text.trim();
    let url = text
        .strip_prefix('<')
        .and_then(|inner| inner.strip_suffix('>'))
        .map_or(text, |inner| inner.split('|').next().unwrap_or(inner));
    pr_link(url)
}

pub fn repo_links(text: &str) -> Vec<String> {
    hrefs(text)
        .into_iter()
        .filter_map(|href| {
            let found = REPO.captures(href)?;
            Some(format!("{}/{}", &found[1], &found[2]))
        })
        .collect()
}

pub fn ticket_ids(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for ticket in TICKET.captures_iter(text) {
        let id = format!("{}-{}", ticket[1].to_uppercase(), &ticket[2]);
        if !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

pub fn derived_slug(task: &str, max: usize) -> String {
    let mut slug = String::new();
    for c in task.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-')
        .chars()
        .take(max)
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

pub struct Investigation {
    pub project: String,
    pub slug: String,
    pub repo: Option<(String, String)>,
    pub ticket: Option<String>,
}

pub fn investigation(
    projects: &[ProjectSpec],
    fallbacks: &[Option<&str>],
    located: Option<(String, String, String)>,
    tickets: &[String],
    text: &str,
) -> Result<Investigation, String> {
    let ticket = tickets.iter().find_map(|ticket| {
        let team = ticket.split('-').next()?;
        projects
            .iter()
            .find(|project| project.linear.as_ref().is_some_and(|map| map.team == team))
            .map(|project| (ticket, project.slug.clone()))
    });
    let (project, repo) = match (located, &ticket) {
        (Some((project, repo, dir)), _) => (project, Some((repo, dir))),
        (None, Some((_, project))) => (project.clone(), None),
        (None, None) => (
            fallbacks
                .iter()
                .flatten()
                .next()
                .map(|project| project.to_string())
                .ok_or("no project, use @fleet start <project> …")?,
            None,
        ),
    };
    let suffix = "-investigate";
    let stem = match &ticket {
        Some((ticket, _)) => ticket.to_lowercase(),
        None => words(text)
            .into_iter()
            .filter(|word| !polite(word))
            .collect::<Vec<_>>()
            .join(" "),
    };
    let stem = derived_slug(&stem, SLUG_MAX - suffix.len());
    let slug = if stem.is_empty() {
        suffix.trim_start_matches('-').to_string()
    } else {
        format!("{stem}{suffix}")
    };
    Ok(Investigation {
        project,
        slug,
        repo,
        ticket: ticket.map(|(ticket, _)| ticket.clone()),
    })
}

static MESSAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^https://[a-z0-9-]+(?:\.enterprise)?\.slack\.com/archives/([CGD][A-Z0-9]{2,20})/p([0-9]{10})([0-9]{6})/?(?:[?#].*)?$",
    )
    .expect("valid pattern")
});

/// The channel and message ts of one Slack message permalink, matched as the
/// whole text: `.../archives/C123/p1796749589800259` is `C123`,
/// `1796749589.800259`.
pub fn message_link(url: &str) -> Option<(String, String)> {
    let found = MESSAGE.captures(url)?;
    Some((found[1].to_string(), format!("{}.{}", &found[2], &found[3])))
}

static MESSAGE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:slack:)?([CGD][A-Z0-9]{2,20}):([0-9]{10}\.[0-9]{6})$").expect("valid pattern")
});

/// The channel and ts of one Slack message, given as its permalink or as its
/// identifier `<channel>:<ts>` (also `slack:<channel>:<ts>`, the chain form a
/// session sees): `C123:1796749589.800259`.
pub fn message_ref(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    message_link(text).or_else(|| {
        let found = MESSAGE_ID.captures(text)?;
        Some((found[1].to_string(), found[2].to_string()))
    })
}

#[cfg(test)]
mod message_link_tests {
    use super::{message_link, message_ref};

    #[test]
    fn message_ref_reads_a_link_or_a_message_identifier() {
        let at = |text: &str| message_ref(text).map(|(c, t)| format!("{c} {t}"));
        for text in [
            "https://acme.slack.com/archives/C0C4S34GD7H/p1796749589800259",
            "C0C4S34GD7H:1796749589.800259",
            "slack:C0C4S34GD7H:1796749589.800259",
            " C0C4S34GD7H:1796749589.800259\n",
        ] {
            assert_eq!(
                at(text).as_deref(),
                Some("C0C4S34GD7H 1796749589.800259"),
                "{text}"
            );
        }
        for bad in [
            "C01 1796749589.800259",
            "c01:1796749589.800259",
            "C01:1796749589800259",
            "C01:1796749589.80025",
            "C01:1796749589.800259:x",
            "slack:C01:1796749589.800259:1796749589.800259",
            "x01:1796749589.800259",
        ] {
            assert_eq!(message_ref(bad), None, "{bad}");
        }
    }

    #[test]
    fn message_link_reads_channel_and_ts() {
        let ts = |url: &str| message_link(url).map(|(c, t)| format!("{c} {t}"));
        assert_eq!(
            ts("https://acme.slack.com/archives/C0C4S34GD7H/p1796749589800259").as_deref(),
            Some("C0C4S34GD7H 1796749589.800259")
        );
        assert_eq!(
            ts("https://acme.slack.com/archives/C01/p1796749589800259?thread_ts=1796749000.000100&cid=C01")
                .as_deref(),
            Some("C01 1796749589.800259")
        );
        for bad in [
            "https://acme.slack.com/archives/x01/p1796749589800259",
            "https://acme.slack.com/archives/C01/p179674958980025",
            "https://evil.example.com/archives/C01/p1796749589800259",
            "https://acme.slack.com.evil.io/archives/C01/p1796749589800259",
            "https://acme.slack.com/archives/C01/p1796749589800259/../x",
            "C01 1796749589.800259",
        ] {
            assert_eq!(message_link(bad), None, "{bad}");
        }
    }
}
