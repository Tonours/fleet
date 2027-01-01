use super::common::database::open_storage;
use fleet::daemon::slack::blocks::{
    BUTTON_MAX, EventCard, FALLBACK_MAX, QUESTION_NOTE_MAX, QUESTION_TEXT_MAX, ReadyCard,
    SECTION_MAX, closed_proposal_message, closed_question_message, event_message, gone_message,
    proposal_message, question_message, ready_message, split_text, unknown_message,
};
use fleet::daemon::slack::redact::redact;
use fleet::storage::db::{
    EventKind, OwnerEvent, ProposalDecision, ProposalRecord, ProposalStatus, QuestionAnswer,
    QuestionFrom, QuestionOption, QuestionRecord, QuestionStatus, RejectReason, SlackMode,
    TicketRecord, TicketState,
};
use serde_json::{Value, json};

fn question(text: &str, labels: &[&str]) -> QuestionRecord {
    QuestionRecord {
        id: "q1".into(),
        from: QuestionFrom::Agent("alpha".into()),
        project: None,
        text: text.into(),
        options: labels
            .iter()
            .enumerate()
            .map(|(index, label)| QuestionOption {
                key: format!("k{}", index + 1),
                label: (*label).into(),
            })
            .collect(),
        status: QuestionStatus::Open,
        created_at: "2026-10-28T00:00:00.000Z".into(),
        answer: None,
        coordinator: false,
        escalated_at: None,
        escalation: Some("Why it needs you".into()),
        recommended: Some("k2".into()),
        recommended_text: None,
        answered_by: None,
        decider_at: None,
        opened: 0,
    }
}

fn proposal(tool: &str, args: Value) -> ProposalRecord {
    ProposalRecord {
        id: "p1".into(),
        agent: "alpha".into(),
        project: None,
        tool: tool.into(),
        args,
        summary: "short".into(),
        preconditions: Vec::new(),
        status: ProposalStatus::Pending,
        created_at: "2026-10-28T00:00:00.000Z".into(),
        expires_at: "2026-10-29T00:00:00.000Z".into(),
        decision: None,
        attempts: 0,
        external_ref: None,
        settled_at: None,
        failure: None,
        decider_at: None,
        settled_via: None,
    }
}

fn blocks(message: &Value) -> &Vec<Value> {
    message["blocks"].as_array().expect("blocks")
}

fn buttons(message: &Value) -> Vec<&Value> {
    blocks(message)
        .iter()
        .filter(|block| block["type"] == "actions")
        .flat_map(|block| block["elements"].as_array().expect("elements"))
        .collect()
}

fn values(message: &Value) -> Vec<&str> {
    buttons(message)
        .iter()
        .map(|button| button["value"].as_str().expect("value"))
        .collect()
}

fn inline(elements: &Value) -> String {
    elements
        .as_array()
        .expect("elements")
        .iter()
        .map(|element| element["text"].as_str().expect("text"))
        .collect()
}

fn texts(message: &Value) -> Vec<String> {
    let mut texts = Vec::new();
    for block in blocks(message) {
        match block["type"].as_str().expect("type") {
            "section" | "header" => {
                texts.push(block["text"]["text"].as_str().expect("text").to_string());
            }
            "context" => texts.push(inline(&block["elements"])),
            "rich_text" => {
                for element in block["elements"].as_array().expect("elements") {
                    if element["type"] == "rich_text_list" {
                        for item in element["elements"].as_array().expect("items") {
                            texts.push(inline(&item["elements"]));
                        }
                    } else {
                        texts.push(inline(&element["elements"]));
                    }
                }
            }
            _ => {}
        }
    }
    texts
}

fn all_text(message: &Value) -> String {
    texts(message).join("\n")
}

fn assert_limits(message: &Value) {
    assert!(message["text"].as_str().expect("text").chars().count() <= FALLBACK_MAX);
    assert!(blocks(message).len() <= 50);
    for block in blocks(message) {
        match block["type"].as_str().unwrap() {
            "section" => {
                assert_eq!(block["text"]["type"], "plain_text");
                assert!(block["text"]["text"].as_str().unwrap().chars().count() <= SECTION_MAX);
            }
            "header" => {
                assert_eq!(block["text"]["type"], "plain_text");
                let text = block["text"]["text"].as_str().unwrap();
                assert!(!text.is_empty() && text.chars().count() <= 150);
            }
            "rich_text" => {
                for element in block["elements"].as_array().unwrap() {
                    if element["type"] != "rich_text_list" {
                        let text = inline(&element["elements"]);
                        assert!(!text.is_empty() && text.chars().count() <= SECTION_MAX);
                    }
                }
            }
            _ => {}
        }
    }
    for button in buttons(message) {
        assert_eq!(button["text"]["type"], "plain_text");
        assert!(button["text"]["text"].as_str().unwrap().chars().count() <= BUTTON_MAX);
    }
    assert!(!message.to_string().contains("\"mrkdwn\""));
}

// it: renders a question with its text, escalation, recommendation and one button per option
#[test]
fn renders_a_question_with_one_button_per_option() {
    let message = question_message(&question("Ship it?", &["Yes", "No"]), 3);
    assert_limits(&message);
    assert_eq!(
        texts(&message),
        [
            "Question for you",
            "Ship it?",
            "Why you: Why it needs you",
            "Recommended: 2. No",
            "Yes",
            "No",
            "Reply in this thread to answer in your own words."
        ]
    );
    assert_eq!(values(&message), ["answer:3:1", "answer:3:2", "words:3"]);
    let ids: Vec<&str> = buttons(&message)
        .iter()
        .map(|button| button["action_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["answer_1", "answer_2", "answer_words"]);
    assert_eq!(buttons(&message)[2]["text"]["text"], "Answer in my words");
    assert_eq!(buttons(&message)[1]["text"]["text"], "2 · No");
    let styles: Vec<&Value> = buttons(&message)
        .iter()
        .map(|button| &button["style"])
        .collect();
    assert_eq!(styles, [&Value::Null, &json!("primary"), &Value::Null]);
    let last = blocks(&message).last().unwrap();
    assert_eq!(
        last["elements"][0]["text"],
        "Reply in this thread to answer in your own words."
    );
    assert_eq!(message["text"], "fleet question: Why it needs you");
}

#[test]
fn renders_a_text_recommendation_without_inventing_an_option() {
    let mut question = question("What next?", &[]);
    question.recommended = None;
    question.recommended_text = Some("Wait until Monday".into());
    let message = question_message(&question, 3);
    assert_limits(&message);
    assert!(texts(&message).contains(&"Recommended: Wait until Monday".to_string()));
    assert_eq!(values(&message), ["words:3"]);
}

// it: caps the home view at 100 blocks and the modal takes 3000 chars
#[test]
fn builds_the_home_view_and_the_answer_modal() {
    let home = fleet::daemon::slack::blocks::home_view(vec![json!({ "type": "divider" }); 150]);
    assert_eq!(home["type"], "home");
    let all = blocks(&home);
    assert_eq!(all.len(), 100);
    assert!(all[98]["type"] == "divider");
    assert!(
        all[99]["elements"][0]["text"]
            .as_str()
            .unwrap()
            .ends_with(" more.")
    );
    let empty = fleet::daemon::slack::blocks::home_view(Vec::new());
    assert_eq!(blocks(&empty)[0]["elements"][0]["text"], "Nothing to show.");
    let modal = fleet::daemon::slack::blocks::answer_modal("{}");
    assert_eq!(modal["type"], "modal");
    assert_eq!(modal["private_metadata"], "{}");
    assert_eq!(modal["blocks"][0]["element"]["max_length"], 3000);
    assert_eq!(modal["blocks"][0]["element"]["multiline"], true);
}

// it: cuts a long option label on the button and keeps it whole in the section
#[test]
fn cuts_a_long_option_label_on_the_button_only() {
    let label = "é".repeat(200);
    let message = question_message(&question("q", &[&label]), 1);
    assert_limits(&message);
    let text = buttons(&message)[0]["text"]["text"].as_str().unwrap();
    assert_eq!(text.chars().count(), BUTTON_MAX);
    assert!(text.starts_with("1 · é"));
    assert!(texts(&message).contains(&label));
}

// it: splits a text across sections at 3000 and 3001 chars
#[test]
fn splits_sections_at_the_limit() {
    let one = question_message(&question(&"a".repeat(3000), &["Yes"]), 1);
    let two = question_message(&question(&"a".repeat(3001), &["Yes"]), 1);
    assert_limits(&one);
    assert_limits(&two);
    let count = |message: &Value| {
        texts(message)
            .iter()
            .filter(|text| text.starts_with('a'))
            .count()
    };
    assert_eq!((count(&one), count(&two)), (1, 2));
}

// it: cuts a 64 KiB question to the text cap and points to the CLI
#[test]
fn cuts_a_huge_question_and_points_to_the_cli() {
    let message = question_message(&question(&"a".repeat(64 * 1024), &["Yes"]), 1);
    assert_limits(&message);
    let blocks = message["blocks"].as_array().unwrap();
    assert!(blocks.len() <= 50);
    let texts = texts(&message);
    let shown: usize = texts
        .iter()
        .filter(|text| text.starts_with('a'))
        .map(|text| text.chars().count())
        .sum();
    assert_eq!(shown, QUESTION_TEXT_MAX);
    assert!(texts.iter().any(|text| {
        text.contains("Cut here: read the full question with `fleet context --question q1`.")
    }));
}

fn shown_chars(message: &Value) -> usize {
    texts(message).iter().map(|text| text.chars().count()).sum()
}

// it: shows a question at the text cap whole and cuts one char above it
#[test]
fn cuts_a_question_text_one_char_above_the_cap() {
    let at = question_message(&question(&"a".repeat(QUESTION_TEXT_MAX), &["Yes"]), 1);
    let above = question_message(&question(&"a".repeat(QUESTION_TEXT_MAX + 1), &["Yes"]), 1);
    assert!(!all_text(&at).contains("Cut here"));
    assert!(all_text(&above).contains("Cut here"));
}

// it: keeps a question with every field over its cap under Slack's total text limit
#[test]
fn bounds_the_whole_question_not_only_its_text() {
    let mut long = question(&"t".repeat(7000), &["Yes", &"o".repeat(200)]);
    long.escalation = Some("e".repeat(7000));
    long.recommended_text = Some("r".repeat(7000));
    let message = question_message(&long, 1);
    assert_limits(&message);
    assert!(shown_chars(&message) < 10_500, "{}", shown_chars(&message));
    let all = all_text(&message);
    assert!(all.contains("fleet context --question q1"));
    assert!(
        !closed_question_message(&long)
            .to_string()
            .contains(&"e".repeat(QUESTION_NOTE_MAX + 1))
    );
}

// it: shows a note at its cap whole and an invalid one above it with the marker
#[test]
fn cuts_an_escalation_one_char_above_the_cap() {
    let mut at = question("short", &["Yes"]);
    at.escalation = Some("e".repeat(QUESTION_NOTE_MAX));
    let mut above = at.clone();
    above.escalation = Some("e".repeat(QUESTION_NOTE_MAX + 1));
    assert!(!all_text(&question_message(&at, 1)).contains("Cut here"));
    assert!(all_text(&question_message(&above, 1)).contains("Cut here"));
}

// it: keeps the limits when a cut lands inside a redaction mask
#[test]
fn keeps_the_limits_when_redaction_meets_a_cut() {
    let mut long = question(&format!("{} token=x end", "a".repeat(2990)), &["Yes"]);
    long.escalation = Some(format!("{} token=x", "e".repeat(QUESTION_NOTE_MAX - 6)));
    let message = question_message(&long, 1);
    assert_limits(&message);
    let note = texts(&message)
        .into_iter()
        .find(|text| text.starts_with("Why you:"))
        .unwrap();
    assert!(
        note.chars().count() <= "Why you: ".len() + QUESTION_NOTE_MAX,
        "{}",
        note.chars().count()
    );
    assert_eq!(redact(&note), note.as_str());
}

// it: a cut inside a secret leaves nothing for another redaction pass to change
#[test]
fn a_cut_inside_a_secret_is_stable_under_redaction() {
    for pad in [
        QUESTION_NOTE_MAX - 8,
        QUESTION_NOTE_MAX - 7,
        QUESTION_NOTE_MAX - 3,
    ] {
        let mut long = question("short", &["Yes"]);
        long.escalation = Some(format!("{} token=abcdefghij tail", "e".repeat(pad)));
        let note = texts(&question_message(&long, 1))
            .into_iter()
            .find(|text| text.starts_with("Why you:"))
            .unwrap();
        assert_eq!(redact(&note), note.as_str(), "{note}");
        assert!(note.chars().count() <= "Why you: ".len() + QUESTION_NOTE_MAX);
        assert!(!note.trim_end_matches('…').ends_with("token="), "{note}");
    }
}

// it: keeps every part, the last included, and the buttons within limits after redaction
#[test]
fn keeps_every_part_and_button_within_limits_after_redaction() {
    let text = format!("{}étoken=x {}", "a".repeat(2999), "b".repeat(1992));
    let parts = split_text(&text, SECTION_MAX);
    assert!(parts.len() >= 2);
    for part in &parts {
        assert!(redact(part).chars().count() <= SECTION_MAX);
    }
    let label = format!("{} token=x", "a".repeat(63));
    let message = question_message(&question("short", &[&label]), 1);
    assert_limits(&message);
    let button = buttons(&message)[0]["text"]["text"].as_str().unwrap();
    assert_eq!(redact(button), button);
}

// it: keeps the open and the closed question under 10k characters with every field at its max
#[test]
fn bounds_the_open_and_the_closed_question_with_every_field_at_max() {
    let labels: Vec<String> = (0..10).map(|_| "o".repeat(200)).collect();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut big = question(&"t".repeat(64 * 1024), &refs);
    big.escalation = Some("e".repeat(2000));
    big.recommended = Some("k2".into());
    big.recommended_text = Some("r".repeat(2000));
    let total = |message: &Value| {
        shown_chars(message)
            + buttons(message)
                .iter()
                .map(|button| button["text"]["text"].as_str().unwrap().chars().count())
                .sum::<usize>()
            + message["text"].as_str().unwrap().chars().count()
    };
    let open = question_message(&big, 1);
    assert_limits(&open);
    assert!(total(&open) < 10_000, "{}", total(&open));
    big.status = QuestionStatus::Answered;
    big.answered_by = Some("owner".into());
    big.answer = Some(QuestionAnswer {
        key: None,
        text: Some("a".repeat(4096)),
        at: "t".into(),
    });
    let closed = closed_question_message(&big);
    assert_limits(&closed);
    assert!(total(&closed) < 10_000, "{}", total(&closed));
}

// it: caps the recommended option's label like its list entry
#[test]
fn caps_the_recommended_option_label() {
    let label = "token=x ".repeat(25);
    let message = question_message(&question("short", &["Yes", label.trim()]), 1);
    let recommended = texts(&message)
        .into_iter()
        .find(|text| text.starts_with("Recommended:"))
        .unwrap();
    assert!(
        recommended.chars().count() <= "Recommended: 2. ".len() + 200,
        "{}",
        recommended.chars().count()
    );
}

// it: cuts a long answer on the closed card
#[test]
fn cuts_a_long_answer_on_the_closed_card() {
    let mut closed = question("short", &["Yes"]);
    closed.status = QuestionStatus::Answered;
    closed.answer = Some(QuestionAnswer {
        key: None,
        text: Some("z".repeat(4096)),
        at: "t".into(),
    });
    let message = closed_question_message(&closed);
    assert!(!all_text(&message).contains(&"z".repeat(QUESTION_NOTE_MAX + 1)));
}

// it: never splits inside an emoji and stays within the limits
#[test]
fn keeps_emoji_whole_and_within_limits() {
    let text = "👩‍👩‍👧😀".repeat(600);
    let message = question_message(&question(&text, &[&"😀".repeat(200)]), 1);
    assert_limits(&message);
    let texts = texts(&message);
    let joined: String = texts[1..texts.len() - 4].concat();
    assert_eq!(joined, text);
    assert!(
        buttons(&message)[0]["text"]["text"]
            .as_str()
            .unwrap()
            .chars()
            .count()
            <= BUTTON_MAX
    );
}

// it: sends markup characters as plain text only
#[test]
fn sends_markup_as_plain_text() {
    let mut item = question("<!channel> *bold*", &["*go* <!here>"]);
    item.escalation = Some("<@U1> `code`".into());
    let message = question_message(&item, 1);
    assert_limits(&message);
    assert!(all_text(&message).contains("<!channel> *bold*"));
    let json = message.to_string();
    assert_eq!(json.matches("<!channel>").count(), 1);
    for block in blocks(&message) {
        if block["type"] == "section" {
            assert_eq!(block["text"]["type"], "plain_text");
        }
    }
    assert!(!json.contains("mrkdwn"));
}

// it: never shows a structured secret in the proposal arguments
#[test]
fn masks_structured_secrets_in_proposal_args() {
    let args = json!({
        "password": "hunter\" tail confidential",
        "secret": {"value": "confidential"},
        "token": ["confidential"],
    });
    let message = proposal_message(&proposal("fleet.config", args), 2, SlackMode::Buttons);
    let text = all_text(&message);
    assert!(!text.contains("confidential"), "{text}");
    assert!(text.contains("\"token\": [redacted]"), "{text}");
}

// it: renders a proposal in buttons mode
#[test]
fn renders_a_proposal_with_approve_and_reject() {
    let message = proposal_message(
        &proposal("fleet.remember", json!({"note": "<!channel>"})),
        2,
        SlackMode::Buttons,
    );
    assert_limits(&message);
    assert_eq!(values(&message), ["approve:2", "reject:2"]);
    let text = all_text(&message);
    assert!(text.starts_with("Proposal · fleet.remember\nshort\n"));
    assert!(text.contains("\"note\": \"<!channel>\""));
    let styles: Vec<&Value> = buttons(&message)
        .iter()
        .map(|button| &button["style"])
        .collect();
    assert_eq!(styles, [&json!("primary"), &json!("danger")]);
}

// it: renders a proposal in confirm mode
#[test]
fn renders_a_proposal_in_confirm_mode() {
    let message = proposal_message(&proposal("fleet.config", json!({})), 4, SlackMode::Confirm);
    assert_limits(&message);
    assert!(
        texts(&message)
            .iter()
            .any(|t| t == "Confirm: fleet.config · short")
    );
    assert_eq!(values(&message), ["confirm:4", "cancel:4"]);
}

// it: renders a proposal in reasons mode
#[test]
fn renders_a_proposal_in_reasons_mode() {
    let message = proposal_message(&proposal("fleet.config", json!({})), 5, SlackMode::Reasons);
    assert_limits(&message);
    assert_eq!(
        values(&message),
        [
            "reason:5:wrong",
            "reason:5:unneeded",
            "reason:5:style",
            "reason:5:other",
            "cancel:5"
        ]
    );
}

// it: offers only Reject when the args are too large for Slack
#[test]
fn offers_only_reject_for_large_args() {
    let args = json!({"blob": "x".repeat(13_000)});
    for mode in [SlackMode::Buttons, SlackMode::Confirm] {
        let message = proposal_message(&proposal("fleet.config", args.clone()), 1, mode);
        assert_limits(&message);
        assert_eq!(values(&message), ["reject:1"]);
        assert!(
            texts(&message)
                .iter()
                .any(|t| t == "Too large for Slack: decide it in `fleet control`, or read it with `fleet context --proposal p1`, then `fleet approve p1` or `fleet reject p1 --reason <reason>`.")
        );
        assert!(!message.to_string().contains("approve:"));
        assert!(!message.to_string().contains("confirm:"));
    }
}

// it: shows an unknown effect without buttons
#[test]
fn shows_an_unknown_effect_without_buttons() {
    let mut item = proposal("linear.comment", json!({}));
    item.status = ProposalStatus::Unknown;
    let message = unknown_message(&item);
    assert_limits(&message);
    assert!(buttons(&message).is_empty());
    assert!(all_text(&message).contains(
        "Settle it in `fleet control`, or read it with `fleet context --proposal p1`, then `fleet settle p1 done` or `fleet settle p1 failed`."
    ));
}

fn ticket(title: &str, url: &str) -> TicketRecord {
    TicketRecord {
        id: "i-1".to_string(),
        identifier: "ENG-1744".to_string(),
        team: "ENG".to_string(),
        team_id: "team-ENG".to_string(),
        project: "server".to_string(),
        title: title.to_string(),
        url: url.to_string(),
        state: TicketState::Queued,
        seen_updated_at: String::new(),
        content_updated_at: None,
        hash: None,
        revision: 0,
        snapshot: None,
        triage: None,
        attempts: 0,
        question: None,
        clarification: None,
        thread: None,
        starting_at: None,
        move_tried_at: None,
        move_attempts: 0,
        moved: false,
        starts: 0,
        note: None,
        specialist: None,
        tick: None,
        order_request: None,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn links(message: &Value) -> Vec<(String, String)> {
    blocks(message)
        .iter()
        .filter(|block| block["type"] == "rich_text")
        .flat_map(|block| block["elements"].as_array().unwrap())
        .flat_map(|element| element["elements"].as_array().unwrap())
        .filter(|element| element["type"] == "link")
        .map(|link| {
            (
                link["text"].as_str().unwrap().to_string(),
                link["url"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

// it: shows a ready PR with a header, the linked ticket and a PR link, without buttons
#[test]
fn shows_a_ready_pr_without_buttons() {
    let title = "Blocked teams and environments stay usable after a plan downgrade <!here>";
    let linear = ticket(title, "https://linear.app/acmeco/issue/ENG-1744");
    let message = ready_message(&ReadyCard {
        number: 8701,
        url: "https://github.com/o/r/pull/8701",
        ticket: Some(&linear),
        slug: "eng-1744-blocked-teams",
        project: "server",
    });
    assert_limits(&message);
    assert!(buttons(&message).is_empty());
    assert_eq!(blocks(&message)[0]["type"], "header");
    assert_eq!(
        texts(&message),
        [
            "PR #8701 ready".to_string(),
            format!("ENG-1744 {title}"),
            "Open PR #8701".to_string(),
            "server · eng-1744-blocked-teams".to_string(),
        ]
    );
    assert_eq!(
        links(&message),
        [
            (
                "ENG-1744".to_string(),
                "https://linear.app/acmeco/issue/ENG-1744".to_string()
            ),
            (
                "Open PR #8701".to_string(),
                "https://github.com/o/r/pull/8701".to_string()
            ),
        ]
    );
    assert!(
        message["text"]
            .as_str()
            .unwrap()
            .starts_with("PR #8701 ready · ENG-1744 Blocked teams")
    );
    let bare = ready_message(&ReadyCard {
        number: 7,
        url: "javascript:alert(1)",
        ticket: None,
        slug: "fix-login",
        project: "app",
    });
    assert_limits(&bare);
    assert!(links(&bare).is_empty());
    assert_eq!(
        texts(&bare),
        ["PR #7 ready", "fix-login", "Open PR #7", "app · fix-login"]
    );
}

// it: closes a question with its outcome and no buttons
#[test]
fn closes_a_question() {
    let mut item = question("Ship it?", &["Yes", "No"]);
    item.status = QuestionStatus::Answered;
    item.answered_by = Some("owner".into());
    item.answer = Some(QuestionAnswer {
        key: Some("k1".into()),
        text: None,
        at: "t".into(),
    });
    let message = closed_question_message(&item);
    assert_limits(&message);
    assert!(buttons(&message).is_empty());
    assert_eq!(texts(&message)[..2], ["Question for you", "Ship it?"]);
    assert_eq!(texts(&message).last().unwrap(), "Answered: Yes · by owner");
    item.answer = Some(QuestionAnswer {
        key: None,
        text: Some("later".into()),
        at: "t".into(),
    });
    assert_eq!(
        texts(&closed_question_message(&item)).last().unwrap(),
        "Answered: later · by owner"
    );
    item.status = QuestionStatus::Withdrawn;
    assert_eq!(
        texts(&closed_question_message(&item)).last().unwrap(),
        "Withdrawn"
    );
}

// it: closes a proposal with each outcome
#[test]
fn closes_a_proposal() {
    let decision = |reason| {
        Some(ProposalDecision {
            at: "t".into(),
            via: "slack".into(),
            reason,
            note: None,
        })
    };
    let last = |status, decision| {
        let mut item = proposal("fleet.remember", json!({}));
        item.status = status;
        item.decision = decision;
        let message = closed_proposal_message(&item);
        assert_limits(&message);
        assert!(buttons(&message).is_empty());
        texts(&message).last().unwrap().to_string()
    };
    assert_eq!(
        last(ProposalStatus::Approved, decision(None)),
        "Approved · by slack"
    );
    assert_eq!(
        last(
            ProposalStatus::Rejected,
            decision(Some(RejectReason::Style))
        ),
        "Rejected (style) · by slack"
    );
    assert_eq!(
        last(ProposalStatus::Done, decision(None)),
        "Done · by slack"
    );
    assert_eq!(last(ProposalStatus::Failed, decision(None)), "Failed");
    assert_eq!(last(ProposalStatus::Expired, None), "Expired");
    assert_eq!(
        last(ProposalStatus::Unknown, decision(None)),
        "Approved · by slack · outcome unknown"
    );
    let gone = gone_message();
    assert_eq!(texts(&gone), ["Gone"]);
    assert!(buttons(&gone).is_empty());
}

fn event(kind: EventKind, body: Value) -> OwnerEvent {
    OwnerEvent {
        id: "e1".into(),
        kind,
        subject: "o/r#7".into(),
        body,
        thread: None,
        outcome: None,
        acted_at: None,
        created_at: "2026-10-28T00:00:00.000Z".into(),
        closed_at: None,
    }
}

fn card(event: &OwnerEvent, draft: bool) -> Value {
    event_message(
        &EventCard {
            verify_automation: false,
            event,
            draft,
            thread: None,
            mode: SlackMode::Buttons,
        },
        3,
    )
}

#[test]
fn offers_each_owner_event_its_typed_actions() {
    use fleet::daemon::slack::blocks::event_actions;
    let dir = crate::common::temp_dir();
    let storage = open_storage(dir.path().join("fleet.sqlite")).expect("open");
    let thread = storage
        .record_thread(&fleet::storage::db::NewThread {
            id: "th-1".into(),
            project: "alpha".into(),
            slug: "fix".into(),
            repo: None,
            dir: "/tmp/work".into(),
            task: "task".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("thread");
    let actions = |event: &OwnerEvent, with: bool| -> Vec<&'static str> {
        event_actions(event, with.then_some(&thread))
            .into_iter()
            .map(|(action, _, _)| action)
            .collect()
    };
    let of = |kind| event(kind, json!({}));
    let idle = event(EventKind::Pane, json!({"why": "idle"}));
    assert_eq!(actions(&idle, true), ["handover", "resolve"]);
    assert_eq!(event_actions(&idle, Some(&thread))[0].1, "Relaunch");
    assert!(actions(&idle, false).is_empty());
    let blocked = of(EventKind::Pane);
    assert_eq!(actions(&blocked, true), ["resolve"]);
    assert!(actions(&blocked, false).is_empty());
    assert_eq!(actions(&of(EventKind::Thread), false), ["retry", "resolve"]);
    assert_eq!(actions(&of(EventKind::Ticket), false), ["retry"]);
    assert_eq!(
        actions(&of(EventKind::Budget), false),
        ["extend", "resolve"]
    );
    assert_eq!(actions(&of(EventKind::Ready), false), ["ready"]);
    assert_eq!(actions(&of(EventKind::Feedback), false), ["start"]);
    assert_eq!(actions(&of(EventKind::Red), false), ["start"]);
    assert!(actions(&of(EventKind::Ended), true).is_empty());
    assert!(actions(&of(EventKind::Report), true).is_empty());
    let mut linked = of(EventKind::Red);
    linked.thread = Some(thread.id.clone());
    let uncertain = event_message(
        &EventCard {
            verify_automation: true,
            event: &linked,
            draft: false,
            thread: Some(&thread),
            mode: SlackMode::Buttons,
        },
        2,
    );
    assert!(all_text(&uncertain).contains("fleet automation acknowledge e1"));
    assert!(values(&uncertain).is_empty());
    let card = event_message(
        &EventCard {
            verify_automation: false,
            event: &idle,
            draft: false,
            thread: Some(&thread),
            mode: SlackMode::Buttons,
        },
        2,
    );
    assert_eq!(values(&card), ["handover:2", "resolve:2"]);
    let confirm = event_message(
        &EventCard {
            verify_automation: false,
            event: &idle,
            draft: false,
            thread: Some(&thread),
            mode: SlackMode::Confirm,
        },
        3,
    );
    assert_eq!(values(&confirm), ["confirm:3", "cancel:3"]);
    assert!(all_text(&confirm).contains("Confirm: resolve thread fix"));
}

#[test]
fn renders_each_owner_event_with_its_one_button() {
    let ready = event(
        EventKind::Ready,
        crate::support::pr_body(7, "Fix <login> & co"),
    );
    let published = card(&ready, false);
    assert_limits(&published);
    assert!(buttons(&published).is_empty());
    assert_eq!(
        published["text"],
        "PR #7 ready for review · Fix &lt;login&gt; &amp; co"
    );
    let draft = card(&ready, true);
    assert_eq!(values(&draft), ["ready:3"]);
    assert_eq!(buttons(&draft)[0]["action_id"], "event_ready");
    assert_eq!(buttons(&draft)[0]["text"]["text"], "Mark ready for review");

    let left = |remarks: usize| {
        let mut body = crate::support::pr_body(7, "Fix login");
        body["order"] = json!("o1");
        body["remarks"] = json!(remarks);
        let message = card(&event(EventKind::Ready, body), false);
        assert_limits(&message);
        message
    };
    let read = "Read them before you merge, in Fleet Desktop or with `fleet order show o1`.";
    for (remarks, title) in [
        (3, "PR #7 ready for review · 3 remarks to read"),
        (1, "PR #7 ready for review · 1 remark to read"),
    ] {
        let message = left(remarks);
        assert_eq!(texts(&message)[0], title);
        assert_eq!(message["text"], format!("{title} · Fix login"));
        assert!(all_text(&message).contains(read));
    }
    assert_eq!(texts(&left(0))[0], "PR #7 ready for review");
    assert!(!all_text(&left(0)).contains("fleet order show"));

    let mut body = crate::support::pr_body(7, "Fix login");
    body["items"] =
        json!([{ "who": "ana", "what": "review", "text": "rename *it*", "url": "https://x/1" }]);
    body["more"] = json!(2);
    let mut feedback = event(EventKind::Feedback, body);
    let message = card(&feedback, false);
    assert_limits(&message);
    let text = all_text(&message);
    assert!(text.contains("ana (review): rename *it* open"), "{text}");
    assert!(text.contains("2 more on GitHub."), "{text}");
    assert_eq!(values(&message), ["start:3"]);
    feedback.thread = Some("th-1".into());
    let owned = card(&feedback, false);
    assert!(buttons(&owned).is_empty());
    assert!(all_text(&owned).contains("Thread th-1 handles it."));
    feedback.thread = None;
    feedback.acted_at = Some("2026-10-28T00:01:00.000Z".into());
    let acting = card(&feedback, false);
    assert!(buttons(&acting).is_empty());
    assert!(all_text(&acting).contains("Working on it…"));

    let mut body = crate::support::pr_body(7, "Fix login");
    body["checks"] = json!(["test", "lint"]);
    let mut red = event(EventKind::Red, body);
    let message = card(&red, false);
    assert!(all_text(&message).contains("test, lint"));
    assert!(all_text(&message).contains("Head aaaaaaa"));
    assert_eq!(buttons(&message)[0]["text"]["text"], "Fix CI");
    red.closed_at = Some("2026-10-28T00:02:00.000Z".into());
    red.outcome = Some("Fixed".into());
    let closed = card(&red, false);
    assert!(buttons(&closed).is_empty());
    assert!(all_text(&closed).contains("Fixed"));

    let mut body = crate::support::pr_body(7, "Fix login");
    body["merged"] = json!(true);
    let merged = card(&event(EventKind::Ended, body), false);
    assert_eq!(texts(&merged)[0], "PR #7 merged");
    assert!(buttons(&merged).is_empty());

    let pane = card(
        &event(
            EventKind::Pane,
            json!({ "name": "alpha", "thread": "fix-login" }),
        ),
        false,
    );
    assert_eq!(texts(&pane)[0], "Pane blocked");
    assert!(all_text(&pane).contains("alpha · thread fix-login"));
    assert!(buttons(&pane).is_empty());

    let thread = card(
        &event(
            EventKind::Thread,
            json!({ "slug": "fix-login", "project": "app", "error": "boom" }),
        ),
        false,
    );
    assert_eq!(texts(&thread)[0], "Thread failed");
    assert_eq!(values(&thread), ["retry:3", "resolve:3"]);
    assert_eq!(buttons(&thread)[0]["text"]["text"], "Relaunch");
    assert_eq!(buttons(&thread)[1]["text"]["text"], "Resolve");

    let ticket = |state: &str| {
        card(
            &event(
                EventKind::Ticket,
                json!({ "identifier": "ENG-1", "title": "Login", "url": "https://l/1", "state": state }),
            ),
            false,
        )
    };
    assert_eq!(texts(&ticket("starting"))[0], "Ticket stuck starting");
    assert_eq!(texts(&ticket("failed"))[0], "Ticket failed");
    assert_eq!(values(&ticket("failed")), ["retry:3"]);
}

// it: splits a plain text on newlines and char boundaries
#[test]
fn splits_text_into_parts() {
    assert!(split_text("", 10).is_empty());
    assert_eq!(split_text("abc", 3), ["abc"]);
    assert_eq!(split_text("abcd", 3), ["abc", "d"]);
    assert_eq!(split_text("ab\ncdef", 5), ["ab\n", "cdef"]);
    let emoji = "😀".repeat(7);
    let parts = split_text(&emoji, 3);
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|part| part.chars().count() <= 3));
    assert_eq!(parts.concat(), emoji);
    let long = "line\n".repeat(2000);
    let parts = split_text(&long, SECTION_MAX);
    assert!(parts.iter().all(|part| part.chars().count() <= SECTION_MAX));
    assert_eq!(parts.concat(), long);
}
