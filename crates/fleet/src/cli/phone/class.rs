//! What a phone may ask, and with which key. A method, an act or an action that is not written here is refused.

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value, json};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Class {
    /// What a client asks first, with either key.
    Opening,
    Everyday,
    Decision,
    /// For the everyday key and the source `local`, and answered by the bridge itself.
    Own,
}

pub(super) const SAVE: &str = "phone-attachment-save";
pub(super) const READ: &str = "phone-attachment-read";
pub(super) const PUSH: &str = "phone-push";

pub(super) fn class(method: &str, params: &Value) -> Option<Class> {
    let act = params["act"].as_str().unwrap_or_default();
    let action = params["action"].as_str().unwrap_or_default();
    Some(match (method, act, action) {
        ("hello" | "status", ..) => Class::Opening,
        ("approve" | "desktop-approve-advice", ..) => Class::Decision,
        ("desktop-order", "start" | "improve" | "learn" | "abandon", _) => Class::Decision,
        ("desktop-order", "retry" | "suspend" | "resume" | "study" | "dismiss", _) => {
            Class::Everyday
        }
        ("desktop-plan", _, "approve" | "authorize" | "abandon") => Class::Decision,
        ("desktop-plan", _, "propose" | "modify" | "pause" | "resume") => Class::Everyday,
        (
            "desktop-ticket",
            _,
            "list" | "teams" | "detail" | "operation" | "import" | "create" | "check" | "retry",
        ) => Class::Everyday,
        (
            "desktop-proof",
            _,
            "detail" | "record" | "prepare" | "share" | "preview" | "publish" | "correct"
            | "operation" | "release",
        ) => Class::Everyday,
        ("desktop-proof-file", _, "file") => Class::Everyday,
        (
            "desktop-review",
            _,
            "detail" | "activity" | "inspect" | "retire" | "preview" | "confirm" | "operation"
            | "check" | "revoke",
        ) => Class::Everyday,
        (
            "board"
            | "item"
            | "jump"
            | "reject"
            | "desktop-access"
            | "desktop-advice"
            | "desktop-agent-change"
            | "desktop-agent-history"
            | "desktop-agent-message"
            | "desktop-agent-stream"
            | "desktop-answer"
            | "desktop-attention"
            | "desktop-blockages"
            | "desktop-conversation"
            | "desktop-decision"
            | "desktop-feed"
            | "desktop-fresh"
            | "desktop-line"
            | "desktop-message"
            | "desktop-operation"
            | "desktop-orders"
            | "desktop-personal"
            | "desktop-read"
            | "desktop-reviews"
            | "desktop-skills"
            | "desktop-snapshot"
            | "desktop-stop"
            | "desktop-watch",
            ..,
        ) => Class::Everyday,
        (SAVE | READ | PUSH, ..) => Class::Own,
        _ => return None,
    })
}

/// One request, read whole: a line that says anything twice, or anything else, is not one.
#[derive(Debug)]
pub(super) struct Request {
    pub id: Option<Value>,
    pub method: String,
    pub params: Option<Value>,
}

impl Request {
    pub fn read(line: &[u8]) -> Result<Self, String> {
        let Once(Value::Object(mut fields)) =
            serde_json::from_slice(line).map_err(|error| error.to_string())?
        else {
            return Err("a request is an object".into());
        };
        let (id, method, params) = (
            fields.remove("id"),
            fields.remove("method"),
            fields.remove("params"),
        );
        let Some(Value::String(method)) = method else {
            return Err("method must be a string".into());
        };
        if !matches!(&id, None | Some(Value::String(_) | Value::Number(_))) {
            return Err("id must be a string or a number".into());
        }
        if !matches!(&params, None | Some(Value::Object(_))) {
            return Err("params must be an object".into());
        }
        if let Some(other) = fields.keys().next() {
            return Err(format!("{other:?} is not a field of a request"));
        }
        Ok(Self { id, method, params })
    }

    pub fn class(&self) -> Option<Class> {
        class(&self.method, self.params.as_ref().unwrap_or(&Value::Null))
    }

    /// The line to relay, written from what was read.
    pub fn line(self) -> String {
        let mut fields = Map::new();
        if let Some(id) = self.id {
            fields.insert("id".into(), id);
        }
        fields.insert("method".into(), json!(self.method));
        if let Some(params) = self.params {
            fields.insert("params".into(), params);
        }
        format!("{}\n", Value::Object(fields))
    }
}

/// A JSON value in which no object names a key twice.
struct Once(Value);

impl<'de> Deserialize<'de> for Once {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(OnceVisitor).map(Self)
    }
}

struct OnceVisitor;

impl<'de> Visitor<'de> for OnceVisitor {
    type Value = Value;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a JSON value")
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("a number is too large"))
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.into()))
    }

    fn visit_string<E: Error>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let mut list = Vec::new();
        while let Some(Once(item)) = items.next_element()? {
            list.push(item);
        }
        Ok(Value::Array(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Value, A::Error> {
        let mut map = Map::new();
        while let Some(key) = fields.next_key::<String>()? {
            if map.contains_key(&key) {
                return Err(A::Error::custom(format!("{key:?} is there twice")));
            }
            let Once(value) = fields.next_value()?;
            map.insert(key, value);
        }
        Ok(Value::Object(map))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, desktop_sources};
    use super::*;
    use regex::Regex;
    use std::collections::BTreeSet;

    /// The part of `source` from `start` to the first `end`.
    fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
        source
            .split_once(start)
            .and_then(|(_, rest)| rest.split_once(end))
            .unwrap_or_else(|| panic!("nothing between {start:?} and {end:?}"))
            .0
    }

    /// The one group that takes part in each match of `pattern`, which has some.
    fn found(source: &str, pattern: &str) -> BTreeSet<String> {
        let found: BTreeSet<String> = Regex::new(pattern)
            .expect("pattern")
            .captures_iter(source)
            .filter_map(|found| Some(found.iter().skip(1).flatten().next()?.as_str().into()))
            .collect();
        assert!(!found.is_empty(), "nothing like {pattern}");
        found
    }

    /// The names that serde gives to the variants of an enum: their own, in lower case, or the one written above.
    fn variants(source: &str, name: &str) -> BTreeSet<String> {
        let body = between(source, &format!("pub enum {name} {{"), "\n}");
        found(
            body,
            r#"(?m)^    (?:#\[serde\(rename = "([a-z-]+)"\)\]\n    [A-Z]\w*|([A-Z]\w*))"#,
        )
        .into_iter()
        .map(|name| name.to_lowercase())
        .collect()
    }

    #[test]
    fn every_method_of_the_desktop_has_a_class() {
        let client = desktop("src-tauri/src/conversation.rs");
        let special = between(
            &client,
            "let (method, params) = match &request {",
            "_ => (format!(\"desktop-{key}\")",
        );
        assert_eq!(
            Vec::from_iter(found(special, r"Request::(\w+)")),
            ["Jump", "Proposal"],
            "these two do not have the method that their name gives"
        );
        let mut methods: BTreeSet<String> = variants(&client, "Request")
            .into_iter()
            .filter(|name| name != "jump" && name != "proposal")
            .map(|name| format!("desktop-{name}"))
            .collect();
        methods.extend(found(
            &desktop_sources(),
            r#""(desktop-[a-z-]+)"|\brequest\([^()"]*"([a-z-]+)"|pub(?:\(crate\))? const \w+: &str = "([a-z-]+)";"#,
        ));
        for method in [
            "hello",
            "status",
            "board",
            "item",
            "approve",
            "jump",
            "desktop-feed",
        ] {
            assert!(methods.contains(method), "{method} is not in {methods:?}");
        }
        let by_act = [
            "desktop-order",
            "desktop-plan",
            "desktop-ticket",
            "desktop-proof",
            "desktop-proof-file",
            "desktop-review",
        ];
        for method in &methods {
            let is_classed = class(method, &Value::Null).is_some();
            assert_ne!(
                is_classed,
                by_act.contains(&method.as_str()),
                "{method} needs a class, or a class for each of its acts"
            );
        }
    }

    #[test]
    fn every_act_and_action_of_the_desktop_has_a_class() {
        let planning = desktop("src/planning.ts");
        let proofs = desktop("src/proofs.ts");
        let union = |source: &str, start: &str| found(between(source, start, ";"), "'([a-z-]+)'");
        for (method, field, names) in [
            (
                "desktop-order",
                "act",
                variants(&desktop("src-tauri/src/line.rs"), "Act"),
            ),
            (
                "desktop-ticket",
                "action",
                union(&planning, "export type TicketAction ="),
            ),
            (
                "desktop-plan",
                "action",
                union(&planning, "export type PlanAction ="),
            ),
            (
                "desktop-proof",
                "action",
                union(&proofs, "export type Command = {"),
            ),
            (
                "desktop-proof-file",
                "action",
                found(&proofs, r"\baction: '([a-z-]+)'"),
            ),
            (
                "desktop-review",
                "action",
                found(
                    &desktop("src/ReviewRequest.tsx"),
                    r"\baction(?::| ===| !==) '([a-z-]+)'",
                ),
            ),
        ] {
            for name in &names {
                assert!(
                    class(method, &json!({field: name})).is_some(),
                    "{method} {name} has no class"
                );
            }
            assert_eq!(class(method, &json!({field: "other"})), None);
            assert_eq!(class(method, &json!({field: [names]})), None);
        }
    }

    #[test]
    fn every_factory_learning_write_uses_the_decision_key() {
        for kind in [
            "launch", "dismiss", "activate", "verdict", "outcome", "other",
        ] {
            let params = json!({"act":"learn","change":{"kind":kind}});
            assert_eq!(class("desktop-order", &params), Some(Class::Decision));
            assert_eq!(class("order-study", &params), None);
        }
    }

    #[test]
    fn a_line_is_one_request_or_nothing() {
        for line in [
            r#"{"method":"status","method":"approve"}"#,
            r#"{"id":1,"id":2,"method":"status"}"#,
            r#"{"method":"desktop-order","params":{"act":"retry","act":"start"}}"#,
            r#"{"method":"desktop-order","params":{"act":"retry","\u0061ct":"start"}}"#,
            r#"{"method":"desktop-read","params":{"a":[{"b":{"c":1,"c":1}}]}}"#,
            r#"{"method":"status"}{"method":"approve"}"#,
            r#"{"method":"status"} approve"#,
            r#"{"method":"status","session":"s1"}"#,
            r#"{"method":"status","params":[]}"#,
            r#"{"method":"status","params":null}"#,
            r#"{"method":"status","id":{}}"#,
            r#"{"method":7}"#,
            r#"{"id":1}"#,
            r#"["status"]"#,
            r#""status""#,
            r#"{"method":"status""#,
            "",
        ] {
            assert!(Request::read(line.as_bytes()).is_err(), "{line}");
        }
        assert!(Request::read(b"{\"method\":\"\xff\"}").is_err());
        let line =
            br#"	{ "params" : {"b":[1,-2,1.5,null,true,"\u0061\n"]}, "method":"m", "id":"7" } "#;
        assert_eq!(
            Request::read(line).expect("request").line(),
            concat!(
                r#"{"id":"7","method":"m","params":{"b":[1,-2,1.5,null,true,"a\n"]}}"#,
                "\n"
            )
        );
    }
}
