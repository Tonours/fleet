//! What engages the owner the most asks for their fingerprint. The bridge refuses
//! it to the everyday key: a decision missing here is refused, never sent by it.
use crate::{conversation, line, missions, proposals};
use serde_json::Value;

const APPROVE_ADVICE: &str = conversation::ADVICE[1];
const PLAN: &str = missions::METHODS[1];

/// What a decision does, in the words of the window. The rest has none.
pub(crate) fn decision(method: &str, params: &Value) -> Option<String> {
    let text = |key: &str| params[key].as_str().unwrap_or_default();
    let reason = match (method, text("act"), text("action")) {
        (proposals::APPROVE, ..) => "Approuver cette proposition",
        (APPROVE_ADVICE, ..) => "Approuver la recommandation",
        (line::ACT, "start", _) => {
            return Some(format!(
                "Lancer l’ordre {} sur {}",
                text("slug"),
                text("project")
            ));
        }
        (line::ACT, "improve", _) => "Lancer cette amélioration",
        (line::ACT, "learn", _) => match params["change"]["kind"].as_str() {
            Some("launch") => "Lancer cette amélioration",
            Some("dismiss") => "Écarter cette amélioration",
            Some("activate") => "Confirmer la mise en service",
            Some("verdict") => "Enregistrer ce bilan",
            _ => "Enregistrer cette observation",
        },
        (line::ACT, "abandon", _) => "Abandonner cet ordre",
        (PLAN, _, "approve") => "Valider ce plan",
        (PLAN, _, "authorize") => "Autoriser la prise en charge Linear",
        (PLAN, _, "abandon") => "Abandonner cette mission",
        _ => return None,
    };
    Some(reason.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{attachments, jump};
    use serde::de::DeserializeOwned;
    use serde_json::json;

    fn quoted(text: &str, mark: char) -> Vec<String> {
        let parts = text.split(mark).skip(1).step_by(2);
        parts.map(str::to_owned).collect()
    }

    /// What a request may be, as serde says it when it meets something else.
    fn variants<T: DeserializeOwned>(other: Value) -> Vec<String> {
        let error = serde_json::from_value::<T>(other).err().unwrap();
        let error = error.to_string();
        let (_, known) = error.split_once("expected one of ").unwrap();
        quoted(known, '`')
    }

    /// The bridge has the same two lists: a new call fails here until it has its key.
    #[test]
    fn each_call_of_the_client_has_its_key() {
        let window = include_str!("../../../src/planning.ts");
        let actions = |kind: &str| {
            let (_, rest) = window.split_once(&format!("type {kind} =")).unwrap();
            quoted(rest.split_once(';').unwrap().0, '\'')
        };
        let (mut decided, mut everyday) = (vec![], vec![]);
        let mut call = |method: &str, key: &str, part: &str| {
            let list = match decision(method, &json!({ key: part })) {
                Some(_) => &mut decided,
                None => &mut everyday,
            };
            list.push(format!("{method} {part}").trim_end().to_owned());
        };
        for method in ["desktop-snapshot", "desktop-feed", "desktop-reviews"] {
            call(method, "", "");
        }
        call(attachments::SAVE, "", "");
        call(attachments::READ, "", "");
        for request in variants::<conversation::Request>(json!({"?": {}})) {
            let method = format!("desktop-{request}");
            let mut with = |key, parts: Vec<String>| {
                parts.iter().for_each(|part| call(&method, key, part));
            };
            match &*request {
                "order" => with("act", variants::<line::Act>(json!({"act": "?"}))),
                "ticket" => with("action", actions("TicketAction")),
                "plan" => with("action", actions("PlanAction")),
                "proposal" => proposals::METHODS
                    .iter()
                    .for_each(|method| call(method, "", "")),
                "jump" => call(jump::METHOD, "", ""),
                _ => call(&method, "", ""),
            }
        }
        assert_eq!(
            decided,
            [
                "desktop-order start",
                "desktop-order abandon",
                "desktop-order improve",
                "desktop-order learn",
                "approve",
                "desktop-plan authorize",
                "desktop-plan approve",
                "desktop-plan abandon",
                "desktop-approve-advice"
            ]
        );
        assert_eq!(
            everyday,
            [
                "desktop-snapshot",
                "desktop-feed",
                "desktop-reviews",
                "phone-attachment-save",
                "phone-attachment-read",
                "desktop-agent-stream",
                "desktop-agent-change",
                "desktop-agent-history",
                "desktop-agent-message",
                "desktop-attention",
                "desktop-access",
                "desktop-blockages",
                "desktop-orders",
                "desktop-line",
                "desktop-order retry",
                "desktop-order suspend",
                "desktop-order resume",
                "desktop-order study",
                "desktop-order dismiss",
                "jump",
                "item",
                "reject",
                "desktop-review",
                "desktop-personal",
                "desktop-proof",
                "desktop-proof-file",
                "desktop-ticket list",
                "desktop-ticket teams",
                "desktop-ticket detail",
                "desktop-ticket operation",
                "desktop-ticket import",
                "desktop-ticket create",
                "desktop-ticket check",
                "desktop-ticket retry",
                "desktop-plan propose",
                "desktop-plan modify",
                "desktop-plan pause",
                "desktop-plan resume",
                "desktop-decision",
                "desktop-answer",
                "desktop-conversation",
                "desktop-message",
                "desktop-fresh",
                "desktop-stop",
                "desktop-skills",
                "desktop-advice",
                "desktop-operation",
                "desktop-read",
                "desktop-watch"
            ]
        );
    }
}
