//! Owner schedule edits. Keep the parsed document as an oracle and only replace source spans.
use super::super::socket::{CallError, CallResult};
use crate::config::{load::markdown_parts, schema::is_name};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{ops::Range, sync::LazyLock};

pub(super) enum Source<'a> {
    Agent { name: &'a str, trigger: &'a str },
    Recap,
}

fn unsupported() -> CallError {
    CallError::ScheduleLayout
}

fn parse_error(err: impl std::fmt::Display) -> CallError {
    CallError::range(format!("invalid schedule source: {err}"))
}

impl<'a> Source<'a> {
    pub fn resolve(id: &'a str) -> CallResult<Self> {
        if id == "recap:prs" {
            return Ok(Self::Recap);
        }
        if let Some((name, trigger)) = id.strip_prefix("agent:").and_then(|s| s.split_once(':'))
            && is_name(name)
            && is_name(trigger)
        {
            return Ok(Self::Agent { name, trigger });
        }
        Err(CallError::range(
            "expected a Fleet agent schedule or recap:prs",
        ))
    }

    pub fn file(&self) -> String {
        match self {
            Self::Agent { name, .. } => format!("agents/{name}.md"),
            Self::Recap => "fleet.toml".into(),
        }
    }

    fn parse(&self, source: &str) -> CallResult<Value> {
        match self {
            Self::Agent { .. } => {
                let (yaml, _) = markdown_parts(source).map_err(parse_error)?;
                // YAML Value rejects duplicate mapping keys before conversion to JSON.
                let doc: serde_yaml_ng::Value =
                    serde_yaml_ng::from_str(yaml).map_err(parse_error)?;
                serde_json::to_value(doc).map_err(parse_error)
            }
            Self::Recap => toml::from_str(source).map_err(parse_error),
        }
    }

    fn pointer(&self, doc: &Value) -> CallResult<String> {
        match self {
            Self::Recap if doc["slack"]["recap_at"].is_array() => Ok("/slack".into()),
            Self::Agent { trigger, .. } => {
                let mut matches = doc["triggers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter(|(_, t)| t["id"].as_str() == Some(trigger));
                let first = matches.next();
                if matches.next().is_some() {
                    return Err(unsupported());
                }
                if let Some((i, t)) = first
                    && t["kind"] == "schedule"
                {
                    return Ok(format!("/triggers/{i}"));
                }
                Err(CallError::range(
                    "schedule changed or is no longer configured",
                ))
            }
            _ => Err(CallError::range("PR recap is no longer configured")),
        }
    }

    pub fn fields(&self, source: &str) -> CallResult<Value> {
        let doc = self.parse(source)?;
        let current = doc.pointer(&self.pointer(&doc)?).ok_or_else(unsupported)?;
        Ok(match self {
            Self::Agent { .. } => {
                let string = |key: &str| {
                    current
                        .get(key)
                        .map(|value| {
                            value.as_str().ok_or_else(|| {
                                CallError::range(format!("schedule {key} must be text"))
                            })
                        })
                        .transpose()
                };
                json!({"cron":string("cron")?.ok_or_else(|| CallError::range("schedule has no cron"))?,
                       "catchUp":string("catchUp")?.unwrap_or("latest"), "description":string("description")?})
            }
            Self::Recap => {
                let times = current["recap_at"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(Value::as_str)
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| CallError::range("recap_at must contain times as text"))?;
                json!({"times":times})
            }
        })
    }

    pub fn patch(&self, original: &str, changes: &Map<String, Value>) -> CallResult<String> {
        let mut expected = self.parse(original)?;
        let pointer = self.pointer(&expected)?;
        let target = expected
            .pointer_mut(&pointer)
            .and_then(Value::as_object_mut)
            .ok_or_else(unsupported)?;
        let mut output = original.to_owned();
        for (field, value) in changes {
            match self {
                Self::Agent { .. } => {
                    let remove = field == "description" && value.is_null();
                    if !matches!(field.as_str(), "description" | "cron" | "catchUp")
                        || !(value.is_string() || remove)
                    {
                        return Err(CallError::range(
                            "expected cron, catchUp or description (text, or null to clear description)",
                        ));
                    }
                    if target.get(field) == Some(value)
                        || (!target.contains_key(field)
                            && (remove || (field == "catchUp" && value == "latest")))
                    {
                        continue;
                    }
                    output = patch_agent(&output, target, field, value.as_str())?;
                    if remove {
                        target.remove(field);
                    } else {
                        target.insert(field.clone(), value.clone());
                    }
                }
                Self::Recap => {
                    let invalid =
                        || CallError::range("PR recap expects times as an array of HH:MM strings");
                    if field != "times" {
                        return Err(invalid());
                    }
                    let times = value
                        .as_array()
                        .ok_or_else(invalid)?
                        .iter()
                        .map(Value::as_str)
                        .collect::<Option<Vec<_>>>()
                        .ok_or_else(invalid)?;
                    let mut sorted = times.clone();
                    sorted.sort_unstable();
                    let mut current: Vec<_> = target["recap_at"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect();
                    current.sort_unstable();
                    if sorted == current {
                        continue;
                    }
                    output = patch_recap(original, &times)?;
                    target.insert("recap_at".into(), json!(times));
                }
            }
        }
        if self.parse(&output).ok().as_ref() != Some(&expected) {
            return Err(unsupported());
        }
        Ok(output)
    }
}

// Recognize single-line scalar fields. Complex YAML remains readable through the schema parser.
// After locating a candidate mapping, match all its semantic fields before editing it.
const QUOTED: &str = r#"'(?:[^'\r\n]|'')*'|"(?:[^"\\\r\n]|\\.)*""#;
static FLOW_MAP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\{(?:[^{}"'\r\n]|'(?:[^'\r\n]|'')*'|"(?:[^"\\\r\n]|\\.)*")*\}"#).unwrap()
});
static FLOW_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"^ *(?P<pair>(?P<key>[A-Za-z]+) *: *(?P<value>{QUOTED}|[^\s#&*!'"\[\]{{}},|>][^#,\[\]{{}}\r\n]*?)) *(?P<end>[,}}])"#
    ))
    .unwrap()
});
static BLOCK_ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^( *)-(?: +|\r?$)").unwrap());
static BLOCK_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r#"(?m)^(?P<prefix> *(?:- +)?)(?P<pair>(?P<key>[A-Za-z]+) *: *(?P<value>{QUOTED}|[^\s#&*!'"\[\]{{}}|>][^#\r\n]*?))(?:[ \t]+#[^\r\n]*)?[ \t]*\r?$"#)).unwrap()
});
// Skip quoted strings and comments before looking for YAML anchors, aliases and tags.
static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)'(?:[^'\r\n]|'')*'|"(?:[^"\\\r\n]|\\.)*"|\#[^\r\n]*|(?:^|[\s,\[\{:])(?P<reference>[&*!][^\s,}\]]+)"#).unwrap()
});
static TRIGGERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^triggers[ ]*:").unwrap());

fn parse_mapping(text: &str) -> Option<Map<String, Value>> {
    serde_yaml_ng::from_str(text).ok()
}

fn quoted(value: &str, previous: &str) -> String {
    if previous.starts_with('\'') {
        return format!("'{}'", value.replace('\'', "''"));
    }
    if !previous.starts_with('"')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && serde_yaml_ng::from_str::<Value>(value).ok() == Some(json!(value))
    {
        return value.into();
    }
    json!(value).to_string()
}

fn flow_change(
    mapping: &str,
    field: &str,
    value: Option<&str>,
) -> CallResult<(Range<usize>, String)> {
    let mut at = 1;
    let mut previous_comma = None;
    loop {
        let parts = FLOW_FIELD
            .captures(&mapping[at..])
            .ok_or_else(unsupported)?;
        let pair = parts.name("pair").unwrap();
        let scalar = parts.name("value").unwrap();
        let end = parts.name("end").unwrap();
        let comma = end.as_str() == ",";
        if &parts["key"] == field {
            return Ok(match value {
                Some(v) => (
                    at + scalar.start()..at + scalar.end(),
                    quoted(v, scalar.as_str()),
                ),
                None if comma => (at + pair.start()..at + end.end(), String::new()),
                None => (
                    previous_comma.ok_or_else(unsupported)?..at + pair.end(),
                    String::new(),
                ),
            });
        }
        if !comma || mapping[at + end.end()..].trim() == "}" {
            let offset = at + pair.end();
            return Ok((
                offset..offset,
                format!(", {field}: {}", quoted(value.ok_or_else(unsupported)?, "")),
            ));
        }
        previous_comma = Some(at + end.start());
        at += end.end();
    }
}

fn block_change(
    item: &str,
    field: &str,
    value: Option<&str>,
) -> CallResult<(Range<usize>, String)> {
    let mut last = None;
    for parts in BLOCK_FIELD.captures_iter(item) {
        let scalar = parts.name("value").unwrap();
        if &parts["key"] == field {
            return Ok(match value {
                Some(v) => (scalar.range(), quoted(v, scalar.as_str())),
                None => {
                    let pair = parts.name("pair").unwrap();
                    // Keep a trailing comment or a sequence dash. Drop an otherwise empty line.
                    let line = parts.get(0).unwrap();
                    let end = line.end() + usize::from(item[line.end()..].starts_with('\n'));
                    if parts["prefix"].contains('-') || item[pair.end()..line.end()].contains('#') {
                        (pair.range(), String::new())
                    } else {
                        (line.start()..end, String::new())
                    }
                }
            });
        }
        last = Some(parts);
    }
    let last = last.ok_or_else(unsupported)?;
    let end = last.get(0).unwrap().end();
    let eol = if item[..end].ends_with('\r') {
        "\r\n"
    } else {
        "\n"
    };
    let at = end - usize::from(eol == "\r\n");
    let indent = " ".repeat(last["prefix"].len());
    Ok((
        at..at,
        format!(
            "{eol}{indent}{field}: {}",
            quoted(value.ok_or_else(unsupported)?, "")
        ),
    ))
}

fn patch_agent(
    source: &str,
    target: &Map<String, Value>,
    field: &str,
    value: Option<&str>,
) -> CallResult<String> {
    let (yaml, _) = markdown_parts(source).map_err(parse_error)?;
    let header = TRIGGERS.find(yaml).ok_or_else(unsupported)?;
    let rest = &yaml[header.end()..];
    let mut lines = rest.split_inclusive('\n');
    let mut length = lines.next().unwrap_or_default().len();
    for line in lines {
        if !line.trim().is_empty() && !line.starts_with([' ', '-', '#', ']']) {
            break;
        }
        length += line.len();
    }
    let yaml = &rest[..length];
    if TOKENS
        .captures_iter(yaml)
        .any(|token| token.name("reference").is_some())
    {
        return Err(unsupported());
    }
    let yaml_start = yaml.as_ptr() as usize - source.as_ptr() as usize;
    let mut candidates = Vec::new();
    for flow in FLOW_MAP.find_iter(yaml) {
        if parse_mapping(flow.as_str()).as_ref() == Some(target) {
            candidates.push((flow.start(), flow_change(flow.as_str(), field, value)?));
        }
    }
    for item in BLOCK_ITEM.captures_iter(yaml) {
        let start = item.get(0).unwrap().start();
        let body = &yaml[start..];
        let indent = item[1].len();
        let mut lines = body.split_inclusive('\n');
        let mut len = lines.next().unwrap().len();
        for line in lines {
            if !line.trim().is_empty()
                && !line.trim_start().starts_with('#')
                && line.len() - line.trim_start_matches(' ').len() <= indent
            {
                break;
            }
            len += line.len();
        }
        let block = &body[..len];
        if !block.trim_start_matches([' ', '-']).starts_with('{')
            && serde_yaml_ng::from_str::<Vec<Map<String, Value>>>(block)
                .ok()
                .as_deref()
                == Some(std::slice::from_ref(target))
        {
            candidates.push((start, block_change(block, field, value)?));
        }
    }
    if candidates.len() != 1 {
        return Err(unsupported());
    }
    let (start, (span, replacement)) = candidates.pop().unwrap();
    let offset = yaml_start + start;
    let mut out = source.to_owned();
    out.replace_range(offset + span.start..offset + span.end, &replacement);
    Ok(out)
}

#[derive(Deserialize)]
struct RecapDoc {
    slack: RecapTable,
}
#[derive(Deserialize)]
struct RecapTable {
    recap_at: Vec<toml::Spanned<String>>,
}

fn patch_recap(source: &str, times: &[&str]) -> CallResult<String> {
    let doc: RecapDoc = toml::from_str(source).map_err(parse_error)?;
    let old = doc.slack.recap_at;
    if old.is_empty() {
        return Err(unsupported());
    }
    let mut out = source.to_owned();
    if times.len() > old.len() {
        let more = times[old.len()..]
            .iter()
            .map(|t| format!(", {}", json!(t)))
            .collect::<String>();
        out.insert_str(old.last().unwrap().span().end, &more);
    }
    for (i, item) in old.iter().enumerate().rev() {
        let span = item.span();
        if let Some(time) = times.get(i) {
            if time != item.get_ref() {
                let text = if source[span.clone()].starts_with('\'') && !time.contains('\'') {
                    format!("'{time}'")
                } else {
                    json!(time).to_string()
                };
                out.replace_range(span, &text);
            }
        } else {
            // Delete the separator before this element, keeping all comments and whitespace.
            if i > 0 {
                let from = old[i - 1].span().end;
                let between = &source[from..span.start];
                let mut offset = from;
                let comma = between
                    .split_inclusive('\n')
                    .find_map(|line| {
                        let index = line.split('#').next()?.find(',').map(|i| offset + i);
                        offset += line.len();
                        index
                    })
                    .ok_or_else(unsupported)?;
                out.replace_range(span, "");
                out.remove(comma);
            } else {
                return Err(CallError::range("PR recap must contain one to four times"));
            }
        }
    }
    Ok(out)
}
