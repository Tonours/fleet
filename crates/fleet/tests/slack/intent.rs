use fleet::config::schema::{
    HarnessKind, HarnessProfile, LinearMode, ProjectLinear, ProjectSpec, Rules,
};
use fleet::daemon::slack::intent::{
    Intent, intent, investigation, linear_keys, pr_links, repo_links, ticket_ids,
};

const PR: &str = "<https://github.com/o/r/pull/7>";

// it: a review needs the word review and an action verb, or only review, polite words and a link
#[test]
fn a_review_is_asked_with_a_verb_or_bare_with_a_link() {
    for text in [
        "peux tu lancer une review stp",
        "Fais une review <https://github.com/o/r/pull/7|the PR> stp",
        &format!("review {PR}"),
        &format!("review, please {PR}"),
        "run a re-review",
        &format!("&gt; une citation\nlance une review {PR}"),
        &format!("lance une review, elle ne compile pas {PR}"),
    ] {
        assert_eq!(intent(text, true), Some(Intent::Review), "{text}");
    }
    for text in [
        "tu peux regarder la review ?",
        "review",
        &format!("ne lance pas de review {PR}"),
        &format!("don't run a review {PR}"),
        &format!("explique la commande \"lance une review\" {PR}"),
        &format!("explique `lance une review` {PR}"),
        &format!("&gt; lance une review\nqu'en penses-tu {PR}"),
        "<https://github.com/o/r/pull/7|lance une review>",
        &format!("lance les tests {PR}"),
        &format!("lance pas de review {PR}"),
        "Explique \"<https://github.com/o/r/pull/7|x\" lance une review>",
        "review <@U2>",
        "review <#C1|general>",
    ] {
        assert_eq!(intent(text, true), None, "{text}");
    }
}

// it: an investigation needs a keyword, in a thread, and a review wins over it
#[test]
fn an_investigation_is_asked_in_a_thread_with_a_keyword() {
    for text in [
        "peux tu investiguer stp",
        "tu peux creuser ?",
        "Enquête sur ce bug",
        "dig into this",
        "Débugger ça stp",
        "investigue pourquoi le webhook ne part pas",
        "peux tu creuser, ça marche pas",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Investigate), "{text}");
        assert_eq!(intent(text, false), None, "{text}");
    }
    for text in ["peux tu checker", "tu peux regarder ?", "ne creuse pas"] {
        assert_eq!(intent(text, true), None, "{text}");
    }
    assert_eq!(
        intent(&format!("investigue puis lance une review {PR}"), true),
        Some(Intent::Review)
    );
}

#[test]
fn natural_phrasings_start_a_review_or_an_investigation() {
    for text in [
        "tu peux review stp",
        "tu peux reviewer cette PR ?",
        "review cette PR stp",
        "peux-tu faire la review de cette PR",
        "fais-moi une review stp",
        &format!("une review stp {PR}"),
        "can you review this PR?",
        &format!("please review {PR}"),
        "review this pls",
        "lance le council sur cette PR",
        &format!("council stp {PR}"),
        "fais une code review stp",
        "tu peux refaire une passe de review ?",
        "relance la review stp",
        &format!("could you do a review of {PR}"),
        "kick off a review",
        "tu peux faire la review de la PR mais ne l'approuve pas",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Review), "{text}");
    }
    for text in [
        "analyse ce ticket stp",
        "tu peux analyser ce ticket ?",
        "fais une analyse stp",
        "une analyse stp",
        "analyze this",
        "tu peux enquêter ?",
        "enquete sur ce bug stp",
        "tu investigues ?",
        "creusez ce bug",
        "débogue ça stp",
        "diagnostique ce bug stp",
        "look into this please",
        "can you root cause this?",
        "tu peux regarder pourquoi ça plante ?",
        "regarde d'où ça vient stp",
        "check why the export fails",
        "trouve la cause stp",
        "peux-tu investiguer ce ticket",
        "vérifie la cause du bug stp",
        "ça ne passe pas, peux tu investiguer",
        "investigue pourquoi le webhook ne part pas",
        "je n'arrive pas à faire marcher l'export, analyse stp",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Investigate), "{text}");
        assert_eq!(intent(text, false), None, "{text}");
    }
    for text in [
        "tu peux regarder la review ?",
        "qu'est-ce que dit la review ?",
        "la review est passée ?",
        "elle a été review hier",
        "j'ai reçu une review, qu'en penses-tu ?",
        "did you see the review?",
        "le council a dit quoi ?",
        &format!("ne lance pas de review {PR}"),
        "je ne veux pas de review",
        "voici mon analyse, qu'en penses-tu ?",
        "l'investigation avance ?",
        "j'ai analysé le bug, c'est le cache",
        "ne creuse pas",
        "tu peux regarder ?",
        "peux tu checker",
        "regarde ce message",
        "résume ce thread stp",
        "review",
        "tu peux résumer la discussion sur la review de Jean ?",
        "le debug log montre quoi ?",
        "j'ai lancé une review hier",
        "qui a fait la review ?",
        "fais un résumé de la review",
        "fais un point sur l'analyse",
        "c'est quoi la cause ?",
        "trouve-moi le lien de la PR",
        "ouvre le debugger",
        "check analytics",
        "regarde les analytics",
        "I left a review",
        "les reviews sont ok ?",
        "re-run CI",
        "please do not review",
        "I don't think we need a review",
        "c'est quoi le statut de l'investigation ?",
        "l'analyse est finie ?",
    ] {
        assert_eq!(intent(text, true), None, "{text}");
    }
}

#[test]
fn a_thread_can_be_asked_for_an_investigation_or_a_review() {
    for text in [
        "peux tu lancer un thread d’analyse afin de comprendre en détail le bug détaillé dans ce thread ainsi que les trois tickets linear lié, lance le thread sur opus 5.6 high, merci !",
        "lance un thread d'analyse stp",
        "tu peux démarrer un nouveau thread d'investigation ?",
        "ouvre une discussion d'analyse sur ce bug",
        "crée-moi un thread d'analyse",
        "fais une session de debug stp",
        "lance un thread pour comprendre ce bug",
        "peux tu lancer un thread afin de mieux comprendre le bug",
        "lance une nouvelle session d'analyse",
        "ouvre une nouvelle discussion pour comprendre ce bug",
        "can you open a thread to understand this crash?",
        "start a new thread for root cause analysis",
        "ne corrige rien, lance un thread d'analyse",
        "démarre une analyse stp",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Investigate), "{text}");
        assert_eq!(intent(text, false), None, "{text}");
    }
    for text in [
        &format!("lance un thread de review stp {PR}"),
        &format!("peux tu ouvrir un nouveau thread de review sur {PR}"),
        &format!("démarre une review {PR}"),
    ] {
        assert_eq!(intent(text, true), Some(Intent::Review), "{text}");
        assert_eq!(intent(text, false), Some(Intent::Review), "{text}");
    }
    for text in [
        "crée un ticket pour lancer un thread de review",
        "crée un ticket, lance un thread de review",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Ticket), "{text}");
    }
    for text in [
        "le thread d'analyse est fini ?",
        "passe le thread d'analyse en pause",
        "ferme le thread d'analyse",
        "fais un résumé du thread d'analyse",
        "j'ai lancé un thread d'analyse hier",
        "je vais lancer un thread d'analyse",
        "qui peut lancer un thread d'analyse ?",
        "comment lancer un thread d'analyse ?",
        "ne lance pas de thread d'analyse",
        "ne lance pas un thread d'analyse",
        "lance pas un thread d'analyse",
        "explique \"lance un thread d'analyse\"",
        "<@UALICE> lance un thread d'analyse",
        "lance un thread pour corriger l'analyse",
        "pas besoin de lancer un thread d'analyse",
        "inutile de lancer un thread d'analyse",
        "impossible de démarrer une session de debug",
        "did you open a thread to understand the crash?",
        "tu as pu lancer un thread d'analyse ?",
        &format!("pas besoin de lancer un thread de review {PR}"),
        "lance un thread pour ajouter un bouton",
        "lance un thread",
        "je voudrais comprendre ce thread",
        "aide-moi à comprendre ce bug",
        &format!("ne lance pas de thread de review {PR}"),
        &format!("le thread de review est fini ? {PR}"),
    ] {
        assert_eq!(intent(text, true), None, "{text}");
    }
}

// it: a ticket is asked in a thread by keyword or a create phrase, unless the owner also asks a fix
#[test]
fn a_ticket_is_asked_in_a_thread() {
    for text in [
        "ticket",
        "ticket stp",
        "Ticket pour ce bug",
        "crée un ticket stp",
        "create a ticket for this",
        "fais un linear-ticket-create",
        "linear-ticket-create stp",
        "ouvre-moi un ticket",
        "ne corrige rien, crée juste un ticket",
        "analyse ce thread puis crée un ticket",
        "crée un ticket, je le corrigerai après",
        "open a new ticket please",
        "tu peux me créer un ticket stp",
        "can you file a ticket",
        "crée un ticket pour corriger le bug de login",
        "create a ticket to implement dark mode",
        "create a ticket to fix the export",
        "Can you create a new Linear ticket?",
        "crée un ticket pour <@UALICE>",
        "No, but create a ticket for the crash.",
        "Can you also create a ticket?",
        "crée un ticket afin d’implémenter l’export",
        "I don't know why it fails\ncreate a ticket",
        "crée le ticket",
        "write the ticket please",
        "Ne corrige pas le bug : crée un ticket.",
        "Create a ticket with enough detail to fix the crash.",
        "crée un ticket avec assez de détails pour corriger le crash",
        "Create a ticket. I’ll update you and fix the crash.",
        "Crée un ticket, je vais corriger le bug moi-même.",
        "Create a ticket, we will fix it next sprint",
        "Create a ticket. I’ll send you the logs and fix the crash myself.",
        "Ne corrige rien : crée un ticket pour chaque test.",
        "Create a ticket. If I fix the crash today, I'll close it.",
        "linear-ticket-create to fix the crash.",
        "Please don't touch the existing ticket: create a new ticket instead.",
        "Create a ticket (link it to the incident).",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Ticket), "{text}");
        assert_eq!(intent(text, false), None, "{text}");
    }
    assert_eq!(
        intent("ne crée pas de ticket, investigue", true),
        Some(Intent::Investigate)
    );
    assert_eq!(
        intent("crée un ticket et investigue", true),
        Some(Intent::Ticket)
    );
    for text in [
        "who can create a ticket?",
        "qui a créé ce ticket ?",
        "Can you explain how to create a ticket?",
        "ticket status?",
        "ticket create a comment",
        "regarde si un ticket existe",
        "passe le ticket en done",
        "check the open tickets",
        "ajoute au ticket",
        "add a comment to the ticket",
        "don't create a ticket",
        "sans créer de ticket",
        "je vais créer un ticket",
        "il a créé un ticket",
        "le skill linear-ticket-create plante",
        "explique \"crée un ticket\"",
        "explique ‘crée un ticket’",
        "explique `crée un ticket`",
        "&gt; crée un ticket\nqu'en penses-tu",
        "crée un ticket et corrige le bug",
        "crée un ticket puis corrige-le",
        "fais un linear-ticket-create suivi d'un plan-implement",
        "create a ticket and fix it",
        "list open tickets",
        "Please do not:\ncreate a ticket for this",
        "surtout pas :\ncrée un ticket",
        "Can <@UALICE> create a ticket for this?",
        "<@UALICE> crée un ticket",
        ":ticket:",
        ":ticket: stp",
        "Create a ticket. I also need you to fix the crash.",
        "Crée un ticket. J’aimerais aussi que tu corriges le bug.",
        "close the ticket, then log ticket numbers",
        "Please do not do the following:\ncreate a ticket",
        "Please explain ‘I’ll do this: create a ticket’",
        "Create a ticket and remember to fix the crash",
        "Create a ticket. Implement the fix.",
        "Open the ticket for the login bug so I can read it",
        "Crée un ticket. Il faut que tu corriges le bug.",
        "Crée un ticket. Je te demande aussi de corriger le bug.",
        "Create a ticket. I’d appreciate it if you could fix the crash too.",
        "You now open a ticket automatically when CI fails?",
        "ouvre le ticket",
        "Create a ticket, we need you to fix the crash",
        "Create a ticket I need you to fix the crash",
        "Crée un ticket il faut que tu corriges le bug",
        "Crée un ticket. Je veux que tu corriges le bug.",
        "Crée un ticket et corrige-le pour que ça marche",
        "Create a ticket with details and then try to fix it",
        "Create a ticket with details and try to fix it",
        "Crée un ticket, il faut corriger le bug",
        "What you must not do for this ticket: create a ticket for each failing test.",
        "Create a ticket. Please use the ticket as a checklist to fix the crash today.",
        "Create a ticket. After I send the logs please fix the crash.",
        "Create a ticket. I need you to reproduce and fix the crash.",
        "Crée un ticket. Je veux que tu le reproduises et le corriges.",
        "Create a ticket. Open the ticket to fix the crash.",
        "Write the ticket ID here.",
        "Create a ticket. We are blocked so please fix the crash.",
        "Donne-moi le numéro du ticket, écris le ticket numéro ici",
    ] {
        assert_eq!(intent(text, true), None, "{text}");
    }
    for text in [
        "crée un ticket et investigue, puis fixe-le",
        "investigate open tickets",
        "debug open ticket crash",
        "investigue et crée un ticket",
        "Please investigate open tickets",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Investigate), "{text}");
    }
}

// it: a fix is a command head: a fix verb after polite or lead words, no negation, no question unless asked with a modal
#[test]
fn a_fix_is_a_command_head() {
    for text in [
        "fix ENG-12",
        "corrige ENG-12 stp",
        "tu peux corriger ça ?",
        "can you fix ENG-12?",
        "please fix this",
        "répare le login",
        "fix ENG-12: checkout review screen crashes",
        "Corrige <https://linear.app/acme/issue/ENG-12/login-loop|ENG-12>",
        "fix T-12",
        "fixez ENG-12 svp",
    ] {
        assert_eq!(intent(text, true), Some(Intent::Fix), "{text}");
        assert_ne!(intent(text, false), Some(Intent::Fix), "{text}");
    }
    for text in [
        "fix status?",
        "fix status? thanks",
        "Can you explain how to fix this?",
        "I can probably help fix this",
        "Don't investigate and fix this",
        "Do not do the following: fix A; fix B",
        "ne corrige pas ENG-1",
        "who will fix ENG-1",
        "the fix is in ENG-1",
        "patch ENG-12 was merged",
        "corrige ENG-12 sans toucher à l'API",
        "fix the review on <https://github.com/o/r/pull/7>",
        "you fix ENG-12",
        "fix ENG-12 ? or not ?",
        "ne corrige rien",
        "don't fix ENG-12",
        "<@UALICE> fix ENG-12",
        "Fix for ENG-12 is ready.",
        "fix merged, thanks",
        "corrige pour ENG-12 en review",
    ] {
        assert_ne!(intent(text, true), Some(Intent::Fix), "{text}");
    }
}

// it: reads Linear keys from the text and from linear.app issue links, upper-cased and once each
#[test]
fn reads_linear_keys() {
    assert_eq!(linear_keys("fix eng-12 and ENG-12"), vec!["ENG-12"]);
    assert_eq!(
        linear_keys("fix <https://linear.app/acme/issue/my_team-7/title|the bug> or WEB-3"),
        vec!["MY_TEAM-7", "WEB-3"]
    );
    assert_eq!(linear_keys("<@U12-3> fix"), Vec::<String>::new());
    assert_eq!(linear_keys("ENG-0 x-ENG-1 ENG-1x"), Vec::<String>::new());
    assert_eq!(linear_keys("(ENG-4), ENG-5."), vec!["ENG-4", "ENG-5"]);
}

// it: reads PR links from hrefs and bare urls only, on github.com, with a positive number
#[test]
fn reads_strict_pr_links() {
    assert_eq!(
        pr_links(
            "<https://github.com/o/r/pull/7/files|https://github.com/x/y/pull/9> and https://github.com/a/b.c/pull/8."
        ),
        [("o/r".to_string(), 7), ("a/b.c".to_string(), 8)]
    );
    for text in [
        "https://github.com.evil.io/o/r/pull/7",
        "https://evil.io/github.com/o/r/pull/7",
        "https://github.com/o/r/pull/7abc",
        "https://github.com/o/r/pull/0",
        "https://github.com/o/r/pull/99999999999999999999",
        "http://github.com/o/r/pull/7",
        "github.com/o/r/pull/7",
        "https://github.com/../../pull/7",
        "https://github.com/o/../pull/7",
        "https://github.com/-o/r/pull/7",
    ] {
        assert!(pr_links(text).is_empty(), "{text}");
    }
    assert_eq!(
        pr_links("https://github.com/o/.github/pull/3"),
        [("o/.github".to_string(), 3)]
    );
    assert_eq!(
        repo_links("<https://github.com/o/r.git> https://github.com/o/r/pull/7"),
        ["o/r", "o/r"]
    );
    assert_eq!(
        ticket_ids("eng-1881 and ENG-1881, see GPT-5 <https://linear.app/x/issue/ENG-3/x>"),
        ["ENG-1881", "GPT-5", "ENG-3"]
    );
}

fn project(slug: &str, team: Option<&str>) -> ProjectSpec {
    ProjectSpec {
        slug: slug.into(),
        goal: "g".into(),
        dir: "/d".into(),
        repos: Vec::new(),
        instructions: String::new(),
        thread_harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: None,
            args: None,
            context_limit: None,
        },
        follow_up_profile: None,
        relay: None,
        rules: Rules::default(),
        can_ask: Vec::new(),
        linear: team.map(|team| ProjectLinear {
            team: team.into(),
            mode: LinearMode::Live,
            ask: false,
            orders: false,
        }),
        setup: None,
        worktree: Default::default(),
        queue: None,
        orders: false,
    }
}

// it: a cited repo wins, then a mapped ticket, then the configured projects
#[test]
fn picks_the_investigation_project() {
    let projects = [project("ops", None), project("product", Some("ENG"))];
    let tickets = ["GPT-5".to_string(), "ENG-1881".to_string()];
    let located = || Some(("ops".to_string(), "o/r".to_string(), "/w/r".to_string()));
    let chosen = investigation(&projects, &[None], located(), &tickets, "x").unwrap();
    assert_eq!(
        (chosen.project, chosen.slug, chosen.repo),
        (
            "ops".to_string(),
            "eng-1881-investigate".to_string(),
            Some(("o/r".to_string(), "/w/r".to_string()))
        )
    );
    let chosen = investigation(&projects, &[None], None, &tickets, "x").unwrap();
    assert_eq!((chosen.project.as_str(), chosen.repo), ("product", None));
    let chosen = investigation(
        &projects,
        &[None, Some("ops")],
        None,
        &["GPT-5".to_string()],
        "Peux tu creuser le crash du checkout des invités stp",
    )
    .unwrap();
    assert_eq!(chosen.project, "ops");
    assert_eq!(chosen.slug, "peux-tu-creuser-le-investigate");
    assert!(chosen.slug.len() <= 30);
    assert_eq!(
        investigation(&projects, &[None, None], None, &[], "stp").map(|chosen| chosen.slug),
        Err("no project, use @fleet start <project> …".to_string())
    );
    assert_eq!(
        investigation(&projects, &[Some("ops")], None, &[], "stp")
            .unwrap()
            .slug,
        "investigate"
    );
}
