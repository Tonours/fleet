use crate::config::schema::ProjectSpec;
use regex::Regex;
use std::sync::LazyLock;

pub const SLUG_MAX: usize = 30;
const POLITE: [&str; 4] = ["stp", "svp", "please", "pls"];
const VERBS: [&str; 26] = [
    "lance",
    "lancer",
    "lances",
    "lancez",
    "fais",
    "faire",
    "refais",
    "refaire",
    "relance",
    "relancer",
    "passe",
    "passer",
    "démarre",
    "démarrer",
    "démarres",
    "démarrez",
    "demarre",
    "demarrer",
    "demarres",
    "demarrez",
    "run",
    "start",
    "launch",
    "trigger",
    "kick",
    "do",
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
const SESSIONS: [&str; 4] = ["thread", "discussion", "session", "fil"];
const TOWARDS: [&str; 14] = [
    "d", "de", "pour", "afin", "mieux", "bien", "une", "la", "l", "of", "for", "to", "a", "the",
];
const UNDERSTAND: [&str; 2] = ["comprendre", "understand"];
// A ticket or a fix is asked only in a clause the owner commands: these words,
// earlier in the clause, make it a negation, someone else's act or a question.
const REFUSALS: [&str; 4] = ["sans", "without", "never", "jamais"];
const SUBJECTS: [&str; 13] = [
    "i", "je", "j", "we", "nous", "on", "il", "elle", "ils", "elles", "he", "she", "they",
];
// The subjects that make a fix the owner's own act.
const FIRST: [&str; 5] = ["i", "je", "j", "we", "nous"];
const QUESTIONS: [&str; 16] = [
    "qui", "who", "quand", "when", "comment", "how", "what", "quoi", "quel", "quelle", "which",
    "combien", "pourquoi", "why", "où", "where",
];
const JOINS: [&str; 5] = ["puis", "then", "ensuite", "mais", "but"];
const CREATE: [&str; 28] = [
    "crée", "crées", "créez", "créer", "cree", "crees", "creez", "creer", "ouvre", "ouvres",
    "ouvrez", "ouvrir", "fais", "faire", "écris", "ecris", "écrire", "ecrire", "rédige", "redige",
    "rédiger", "rediger", "create", "open", "file", "make", "write", "raise",
];
// What may stand between a create verb and `ticket`: an indefinite article
// and a few modifiers. `open the ticket` reads an existing one.
const BETWEEN: [&str; 21] = [
    "a", "an", "un", "une", "des", "moi", "me", "nouveau", "nouvelle", "petite", "new", "linear",
    "autre", "another", "juste", "just", "petit", "also", "aussi", "quick", "rapide",
];
const FIX: [&str; 28] = [
    "fix",
    "fixe",
    "fixer",
    "fixez",
    "corrige",
    "corriges",
    "corrigez",
    "corriger",
    "répare",
    "répares",
    "réparez",
    "réparer",
    "repare",
    "repares",
    "reparez",
    "reparer",
    "résous",
    "resous",
    "résoudre",
    "resoudre",
    "solve",
    "repair",
    "patch",
    "implement",
    "implémente",
    "implemente",
    "implémenter",
    "implementer",
];
// What may come before a create verb in its clause: a create verb after any
// other word is a noun or an adjective (`investigate open tickets`).
const LEAD: [&str; 30] = [
    "tu",
    "peux",
    "pourrais",
    "pouvez",
    "pourriez",
    "vous",
    "me",
    "m",
    "moi",
    "merci",
    "de",
    "d",
    "you",
    "can",
    "could",
    "would",
    "will",
    "just",
    "juste",
    "go",
    "ahead",
    "ok",
    "okay",
    "hey",
    "salut",
    "alors",
    "also",
    "aussi",
    "now",
    "maintenant",
];
// A definite article may follow a create verb, but not `ouvre`/`open`:
// `open the ticket` reads an existing one, `crée le ticket` asks one.
const DEFINITE: [&str; 4] = ["le", "la", "l", "the"];
const OPENS: [&str; 5] = ["ouvre", "ouvres", "ouvrez", "ouvrir", "open"];
// After `the ticket`, these name a part of an existing one: `write the ticket
// ID`.
const REFERS: [&str; 9] = [
    "id", "number", "numéro", "numero", "link", "lien", "url", "key", "ref",
];
const MODALS: [&str; 9] = [
    "can", "could", "would", "will", "peux", "pourrais", "pouvez", "pourriez", "peut",
];
/// The verbs that head an `@fleet fix` command. No `patch`, `implement` or
/// `solve`: those read as nouns or plans.
const FIX_HEAD: [&str; 16] = [
    "fix", "fixe", "fixez", "fixer", "corrige", "corriges", "corrigez", "corriger", "répare",
    "répares", "réparez", "réparer", "repare", "repares", "reparez", "reparer",
];
/// Anywhere in a fix command, these make it no command: `t` is the tail of
/// `can't`, `won't`.
const FIX_VETO: [&str; 4] = ["pas", "rien", "t", "nothing"];
/// Right after a fix verb, these make it a noun: `fix for ENG-12 is ready`.
const FIX_NOUN: [&str; 15] = [
    "for", "is", "was", "has", "landed", "merged", "ready", "shipped", "done", "pour", "est", "a",
    "été", "de", "du",
];
// Right after `ticket`, these make a fix word the ticket's purpose, not a
// request: `crée un ticket pour corriger le login`.
const PURPOSE: [&[&str]; 4] = [&["pour"], &["to"], &["afin", "de"], &["afin", "d"]];

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<([^<>|\s]+)(?:\|[^<>]*)?>|(https://[^\s<>]+)").expect("valid pattern")
});
static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?s)```.*?```|`[^`]*`|"[^"]*"|“[^”]*”|‘(?:[^’]|’\p{L})*’|«[^»]*»|(?m:^[ \t]*(?:>|&gt;)[^\n]*$)"#,
    )
    .expect("valid pattern")
});
// Someone else's mention reads as another subject (`can <@U1> create a
// ticket`), and an emoji code (`:ticket:`) is no word.
static MENTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<@[A-Z0-9]+(?:\|[^<>]*)?>").expect("valid pattern"));
static EMOJI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r":[a-z0-9_+-]+:").expect("valid pattern"));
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
    Ticket,
    Investigate,
    Fix,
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

/// The clauses of a message, as words: split on punctuation and on the words
/// that chain two requests, so a negation never reaches the next request.
/// `et`/`and` do not split: `ne crée pas de ticket et …` stays negated.
fn clauses(text: &str) -> Vec<Vec<String>> {
    // Each clause with the separator that ends it, if any.
    let mut clauses = Vec::new();
    for part in text.split_inclusive([',', ';', '.', '!', '?', ':', '\n']) {
        let end = part.chars().last().filter(|end| ":\n".contains(*end));
        let mut clause = Vec::new();
        for word in words(part) {
            if JOINS.contains(&word.as_str()) {
                clauses.push((std::mem::take(&mut clause), None));
            } else {
                clause.push(word);
            }
        }
        clauses.push((clause, end));
    }
    // A negation before a colon (`please do not do the following:`), or a
    // line that only negates, carries to the next clause.
    let mut joined: Vec<Vec<String>> = Vec::new();
    let mut carried: Vec<String> = Vec::new();
    for (clause, end) in clauses {
        if clause.is_empty() {
            continue;
        }
        let negates = clause.iter().any(|word| {
            NEGATIONS.contains(&word.as_str()) || REFUSALS.contains(&word.as_str()) || word == "pas"
        });
        // A clause that negates its own fix or ticket spends its negation:
        // `ne corrige pas le bug : crée un ticket`. One that negates a bare
        // `do` heads a list: `what you must not do for this ticket:`.
        let has = |set: &[&str]| clause.iter().any(|word| set.contains(&word.as_str()));
        let spent = has(&FIX) || (has(&["ticket", "tickets"]) && !has(&["do", "does", "faire"]));
        let carries = match end {
            Some(':') => negates && !spent,
            Some(_) => negates && only_negates(&clause),
            None => false,
        };
        let mut clause = [std::mem::take(&mut carried), clause].concat();
        if carries {
            carried = std::mem::take(&mut clause);
        } else {
            joined.push(clause);
        }
    }
    if !carried.is_empty() {
        joined.push(carried);
    }
    joined
}

fn only_negates(clause: &[String]) -> bool {
    clause.iter().all(|word| {
        polite(word)
            || NEGATIONS.contains(&word.as_str())
            || REFUSALS.contains(&word.as_str())
            || ["do", "does", "t", "pas", "surtout"].contains(&word.as_str())
    })
}

/// The owner commands the word at `at`: nothing before it in its clause
/// negates it, gives it another subject or makes it a question.
fn commanded(clause: &[String], at: usize) -> bool {
    let before = &clause[..at];
    // `I need you to fix it`, `il faut que tu corriges`: fleet is the subject
    // again.
    let other = before
        .iter()
        .rposition(|word| SUBJECTS.contains(&word.as_str()))
        .is_some_and(|subject| {
            !before[subject + 1..].windows(2).any(|pair| {
                (pair[0] == "you" && pair[1] == "to")
                    || (["que", "qu"].contains(&pair[0].as_str())
                        && ["tu", "vous"].contains(&pair[1].as_str()))
            })
        });
    !other
        && !before.iter().any(|word| {
            let word = word.as_str();
            NEGATIONS.contains(&word) || REFUSALS.contains(&word) || QUESTIONS.contains(&word)
        })
        && !clause
            .get(at + 1)
            .is_some_and(|word| ["pas", "not", "jamais", "rien"].contains(&word.as_str()))
}

fn verb_before(clause: &[String], at: usize) -> bool {
    clause[at.saturating_sub(3)..at]
        .iter()
        .any(|word| VERBS.contains(&word.as_str()) || CREATE.contains(&word.as_str()))
}

fn opens_clause(clause: &[String], verb: usize) -> bool {
    let lead = &clause[..verb];
    let has = |set: &[&str]| lead.iter().any(|word| set.contains(&word.as_str()));
    commanded(clause, verb)
        && lead
            .iter()
            .all(|word| polite(word) || LEAD.contains(&word.as_str()))
        // `you open a ticket?` asks how fleet works: `you` needs a modal, as
        // in `can you`, `tu peux`.
        && (!has(&["you", "tu", "vous"]) || has(&MODALS))
}

fn session_for(clause: &[String], wanted: &dyn Fn(&[String], usize) -> bool) -> bool {
    let commands = |verb: usize| {
        let word = clause[verb].as_str();
        (VERBS.contains(&word) || CREATE.contains(&word)) && opens_clause(clause, verb)
    };
    (0..clause.len()).any(|session| {
        let verb = clause[..session]
            .iter()
            .rposition(|word| !BETWEEN.contains(&word.as_str()));
        let subject = (session + 1..clause.len())
            .find(|&at| wanted(clause, at) || !TOWARDS.contains(&clause[at].as_str()));
        SESSIONS.contains(&clause[session].as_str())
            && verb.is_some_and(commands)
            && subject.is_some_and(|at| wanted(clause, at))
    })
}

fn tickets_in(clause: &[String]) -> bool {
    let ticket = |at: usize| {
        (clause[at] == "ticket" || clause[at] == "tickets")
            && !(at > 0
                && DEFINITE.contains(&clause[at - 1].as_str())
                && clause
                    .get(at + 1)
                    .is_some_and(|word| REFERS.contains(&word.as_str())))
    };
    let created = |at: usize| {
        (at.saturating_sub(4)..at).any(|verb| {
            CREATE.contains(&clause[verb].as_str())
                && opens_clause(clause, verb)
                && clause[verb + 1..at].iter().all(|word| {
                    BETWEEN.contains(&word.as_str())
                        || (DEFINITE.contains(&word.as_str())
                            && !OPENS.contains(&clause[verb].as_str()))
                })
        })
    };
    let skill = |at: usize| {
        clause[at..].starts_with(&["linear".into(), "ticket".into(), "create".into()])
            && commanded(clause, at)
            && (at == 0 || verb_before(clause, at))
    };
    (0..clause.len()).any(|at| (ticket(at) && created(at)) || skill(at))
}

fn fixes_in(clause: &[String]) -> bool {
    // `to`, `pour` or `afin de` before the fix, after a created ticket of the
    // same clause with no `and` nor subject between: `a ticket with enough
    // detail to fix it`, not `use the ticket as a checklist to fix it` nor
    // `a ticket I need you to fix it`.
    let purpose = |at: usize| {
        PURPOSE.iter().any(|lead| {
            if at <= lead.len() || clause[at - lead.len()..at] != **lead {
                return false;
            }
            let span = &clause[..at - lead.len()];
            let from = span
                .iter()
                .rposition(|word| ["and", "et"].contains(&word.as_str()))
                .map_or(0, |and| and + 1);
            let span = &span[from..];
            let after = span
                .iter()
                .rposition(|word| ["ticket", "tickets"].contains(&word.as_str()))
                .map_or(span.len(), |ticket| ticket + 1);
            tickets_in(span)
                && !span[after..].iter().any(|word| {
                    SUBJECTS.contains(&word.as_str())
                        || ["you", "tu", "vous", "te", "t"].contains(&word.as_str())
                })
        })
    };
    // A fix whose subject is the owner is their own act (`I'll update you and
    // fix it`), unless they hand it to fleet (`je te demande de`, `I need you
    // to`, `que tu`; a bare `you`, `tu` or `te` only with no `and` before the
    // fix) or a `please` asks it.
    let own = |at: usize| {
        clause[..at]
            .iter()
            .rposition(|word| SUBJECTS.contains(&word.as_str()))
            .filter(|subject| FIRST.contains(&clause[*subject].as_str()))
            .is_some_and(|subject| {
                let handed = |n: usize| {
                    let (word, next) = (clause[n].as_str(), clause[n + 1].as_str());
                    (word == "you" && next == "to")
                        || (["que", "qu"].contains(&word) && ["tu", "vous"].contains(&next))
                        || (["te", "t", "you", "tu", "vous"].contains(&word)
                            && !clause[n + 1..at]
                                .iter()
                                .any(|word| ["and", "et"].contains(&word.as_str())))
                };
                !(subject + 1..at).any(|n| handed(n) || polite(&clause[n]))
            })
    };
    (0..clause.len()).any(|at| {
        let word = clause[at].as_str();
        let fix = FIX.contains(&word)
            && (!["fix", "patch"].contains(&word)
                || at == 0
                || !NOUNISH.contains(&clause[at - 1].as_str())
                || verb_before(clause, at));
        let plan = clause[at..].starts_with(&["plan".into(), "implement".into()]);
        // Any subject may ask the fix (`je te demande de corriger`, `if you
        // could fix`): only a negation keeps the ticket alone.
        let negated = clause[..at]
            .iter()
            .any(|word| NEGATIONS.contains(&word.as_str()) || REFUSALS.contains(&word.as_str()))
            || clause
                .get(at + 1)
                .is_some_and(|word| ["pas", "not", "jamais", "rien"].contains(&word.as_str()));
        (fix || plan) && !negated && !purpose(at) && !own(at)
    })
}

/// A ticket is asked by a create phrase the owner commands, or by a message
/// that is only `ticket` with polite or filler words. A fix asked with it
/// wins: that is no ticket alone.
fn ticket(text: &str) -> bool {
    let clauses = clauses(text);
    let all: Vec<&String> = clauses.iter().flatten().collect();
    let bare = all
        .first()
        .is_some_and(|word| *word == "ticket" || *word == "tickets")
        && all[1..].iter().all(|word| {
            polite(word)
                || NOUNISH.contains(&word.as_str())
                || FILLER.contains(&word.as_str())
                || *word == "pour"
                || *word == "for"
        });
    (bare || clauses.iter().any(|clause| tickets_in(clause)))
        && !clauses.iter().any(|clause| fixes_in(clause))
}

/// A fix is asked only as a command head: polite or lead words, then a fix
/// verb. A false fix moves a Linear ticket and starts code work, a missed one
/// only reaches the chief, so any negation, a PR link or a question without a
/// modal (`fix status?`) makes it none.
fn fix_asked(raw: &str, marked: &str) -> bool {
    if !pr_links(raw).is_empty() {
        return false;
    }
    let words = words(&LINEAR_KEY.replace_all(marked, " ticket "));
    let Some(verb) = words
        .iter()
        .position(|word| FIX_HEAD.contains(&word.as_str()))
    else {
        return false;
    };
    if words
        .get(verb + 1)
        .is_some_and(|word| FIX_NOUN.contains(&word.as_str()))
    {
        return false;
    }
    let lead = &words[..verb];
    let modal = lead.iter().any(|word| MODALS.contains(&word.as_str()));
    let addressed = lead
        .iter()
        .any(|word| ["you", "tu", "vous"].contains(&word.as_str()));
    let text = marked.trim_end();
    let question = text.contains('?');
    lead.iter()
        .all(|word| polite(word) || LEAD.contains(&word.as_str()))
        && (!addressed || modal)
        && (!question || (modal && text.ends_with('?') && text.matches('?').count() == 1))
        && !words.iter().any(|word| {
            let word = word.as_str();
            NEGATIONS.contains(&word) || REFUSALS.contains(&word) || FIX_VETO.contains(&word)
        })
}

/// Words that name nothing to fix: `fix this`, `s'il te plaît`.
const FIX_BLANK: [&str; 10] = [
    "ça", "ca", "this", "it", "s", "il", "te", "vous", "plaît", "plait",
];

/// Whether `text` is a fix verb with nothing that could describe what to fix:
/// `fix stp`, `tu peux corriger ça ?`.
pub fn fix_only(text: &str) -> bool {
    let unmentioned = MENTION.replace_all(text, " ");
    words(&EMOJI.replace_all(&unmentioned, " "))
        .iter()
        .all(|word| {
            let word = word.as_str();
            polite(word)
                || FIX_HEAD.contains(&word)
                || LEAD.contains(&word)
                || MODALS.contains(&word)
                || FIX_BLANK.contains(&word)
        })
}

/// The owner's command in `text`. A fix, a ticket or an investigation is asked
/// only where `delegates` allows one: not in the DM. A fix head wins over a
/// review word: `fix ENG-12: checkout review screen crashes`.
pub fn intent(text: &str, delegates: bool) -> Option<Intent> {
    let unlinked = LINK.replace_all(text, " ");
    let unquoted = QUOTED.replace_all(&unlinked, " ");
    let marked = EMOJI
        .replace_all(&MENTION.replace_all(text, " il "), " ")
        .into_owned();
    let marked = LINK.replace_all(&marked, " ");
    let marked = QUOTED.replace_all(&marked, " ");
    if delegates && fix_asked(text, &marked) {
        return Some(Intent::Fix);
    }
    let words = words(&unquoted);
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
    let clauses = clauses(&marked);
    let session = |wanted: &dyn Fn(&[String], usize) -> bool| {
        clauses.iter().any(|clause| session_for(clause, wanted))
    };
    if (linked || !lone)
        && (0..words.len()).any(|at| review(at) && asked(&words, at, linked && only(&review)))
    {
        return Some(Intent::Review);
    }
    if delegates && ticket(&marked) {
        return Some(Intent::Ticket);
    }
    if session(&|clause, at| reviews(&clause[at])) {
        return Some(Intent::Review);
    }
    if !delegates {
        return None;
    }
    ((0..words.len()).any(|at| investigate(at) && asked(&words, at, only(&investigate)))
        || session(&|clause, at| {
            investigates(clause, at) || UNDERSTAND.contains(&clause[at].as_str())
        }))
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

static LINEAR_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^A-Za-z0-9_-])([a-z][a-z0-9_]{0,31}-[1-9][0-9]{0,12})(?:$|[^A-Za-z0-9_-])",
    )
    .expect("valid pattern")
});
static LINEAR_ISSUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^https://linear\.app/[a-z0-9_-]+/issue/([a-z][a-z0-9_]{0,31}-[1-9][0-9]{0,12})(?:[/?#].*)?$")
        .expect("valid pattern")
});

/// The Linear keys `text` names, upper-cased, first seen first, with the
/// grammar Desktop accepts (`MY_TEAM-12`). A Linear issue link counts as its
/// key; any other link and any mention count for nothing.
pub fn linear_keys(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut push = |key: &str| {
        let key = key.to_ascii_uppercase();
        if !found.contains(&key) {
            found.push(key);
        }
    };
    for href in hrefs(text) {
        if let Some(key) = LINEAR_ISSUE.captures(href) {
            push(&key[1]);
        }
    }
    let unmentioned = MENTION.replace_all(text, " ");
    let bare = LINK.replace_all(&unmentioned, " ");
    let mut at = 0;
    while let Some(key) = LINEAR_KEY.captures_at(&bare, at) {
        let key = key.get(1).expect("key group");
        push(key.as_str());
        at = key.end();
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
