//! Keep only fields used by seen(). In particular, tool_result.content and
//! nested tool output are validated without building a JSON tree.
use super::usage::{Key, StrictDiscard};
use super::{Json, TOOL_SUMMARY_KEYS, Value};
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

#[derive(Clone, Copy)]
enum Field {
    Entry,
    Message,
    Content,
    Block,
    Input,
    Scalar,
}

impl<'de> DeserializeSeed<'de> for Field {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Field {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a transcript field")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut out = Json::new();
        while let Some(Key(key)) = map.next_key()? {
            let field = match (self, key.as_ref()) {
                (Self::Entry, "message") => Self::Message,
                (Self::Message, "content") => Self::Content,
                (Self::Block, "input" | "arguments") => Self::Input,
                (
                    Self::Entry,
                    "timestamp" | "type" | "isSidechain" | "isApiErrorMessage" | "error",
                )
                | (Self::Message, "role" | "toolCallId" | "stopReason" | "errorMessage")
                | (Self::Block, "type" | "id" | "name" | "tool_use_id" | "text") => Self::Scalar,
                (Self::Input, k) if TOOL_SUMMARY_KEYS.contains(&k) => Self::Scalar,
                _ => {
                    map.next_value::<StrictDiscard>()?;
                    continue;
                }
            };
            out.insert(key.into_owned(), map.next_value_seed(field)?);
        }
        Ok(Value::Object(out))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        if !matches!(self, Self::Content) {
            while seq.next_element::<StrictDiscard>()?.is_some() {}
            return Ok(Value::Null);
        }
        let mut blocks = Vec::new();
        while let Some(block) = seq.next_element_seed(Self::Block)? {
            if block.is_object() {
                blocks.push(block)
            }
        }
        Ok(Value::Array(blocks))
    }
    fn visit_str<E>(self, s: &str) -> Result<Value, E> {
        Ok(if matches!(self, Self::Scalar) {
            Value::String(s.into())
        } else {
            Value::Null
        })
    }
    fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
        Ok(Value::Bool(b))
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_f64<E>(self, _: f64) -> Result<Value, E> {
        Ok(Value::Null)
    }
}

pub(super) fn project(line: &str) -> Option<Json> {
    let mut de = serde_json::Deserializer::from_str(line);
    let Value::Object(entry) = Field::Entry.deserialize(&mut de).ok()? else {
        return None;
    };
    de.end().ok()?;
    Some(entry)
}

#[test]
fn results_drop_bodies_but_still_validate_the_whole_line() {
    let line = r#"{"message":{"content":[{"type":"tool_result","content":[{"text":"private body"}],"tool_use_id":"a"}]}}"#;
    let entry = project(line).unwrap();
    let result = &entry["message"]["content"][0];
    assert!(result.get("content").is_none());
    assert_eq!(result["tool_use_id"], "a");
    assert!(project(&format!("{line} trailing")).is_none());
    assert!(project(&line.replace("private body", r"\ud800")).is_none());
}
