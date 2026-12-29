//! Byte-exact `JSON.stringify` and the sha256 helper behind persisted digests.
//!
//! The proposal digest (`src/daemon/proposals.ts`) hashes the bytes of
//! `JSON.stringify` of a value that went through `JSON.parse`, so the Rust
//! side must reproduce those bytes, not merely equivalent JSON:
//!
//! - object keys that are canonical array indices ("0" to "4294967294") come
//!   first in ascending numeric order, then the other keys in insertion order;
//! - numbers print like `Number.prototype.toString` (every number is a
//!   double: `1.0` is `1`, `1e21` is `1e+21`, `-0` is `0`);
//! - strings escape `\b \f \n \r \t \" \\` and other C0 controls as lowercase
//!   `\u00xx`; nothing else (not `/`, not U+2028/9, not non-ASCII).

use serde_json::Value;
use sha2::{Digest, Sha256};

/// `JSON.stringify(value)` for a value produced by `JSON.parse`.
pub fn js_stringify(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

/// Lowercase hex sha256 of the UTF-8 bytes of `text`
/// (`createHash("sha256").update(text).digest("hex")`).
pub fn sha256_hex(text: &str) -> String {
    sha256_hex_of(text.as_bytes())
}

pub fn sha256_hex_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => match number.as_f64() {
            Some(float) => out.push_str(&js_number(float)),
            None => out.push_str("null"),
        },
        Value::String(text) => write_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (position, (key, item)) in js_entries(map).into_iter().enumerate() {
                if position > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(item, out);
            }
            out.push('}');
        }
    }
}

/// `Object.entries` order of a parsed object: canonical array indices
/// ascending first, then the other keys in insertion order.
pub fn js_entries(map: &serde_json::Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut indexed: Vec<(u32, &String, &Value)> = Vec::new();
    let mut named: Vec<(&String, &Value)> = Vec::new();
    for (key, item) in map {
        match array_index(key) {
            Some(index) => indexed.push((index, key, item)),
            None => named.push((key, item)),
        }
    }
    indexed.sort_by_key(|(index, _, _)| *index);
    indexed
        .into_iter()
        .map(|(_, key, item)| (key, item))
        .chain(named)
        .collect()
}

/// `JSON.stringify(value, null, 2)` for a value produced by `JSON.parse`.
pub fn js_stringify_pretty(value: &Value) -> String {
    let mut out = String::new();
    write_pretty(value, 0, &mut out);
    out
}

fn write_pretty(value: &Value, depth: usize, out: &mut String) {
    let indent = |level: usize, out: &mut String| {
        out.push('\n');
        out.push_str(&"  ".repeat(level));
    };
    match value {
        Value::Array(items) if !items.is_empty() => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                indent(depth + 1, out);
                write_pretty(item, depth + 1, out);
            }
            indent(depth, out);
            out.push(']');
        }
        Value::Object(map) if !map.is_empty() => {
            out.push('{');
            for (position, (key, item)) in js_entries(map).into_iter().enumerate() {
                if position > 0 {
                    out.push(',');
                }
                indent(depth + 1, out);
                write_string(key, out);
                out.push_str(": ");
                write_pretty(item, depth + 1, out);
            }
            indent(depth, out);
            out.push('}');
        }
        other => write_value(other, out),
    }
}

/// A canonical array index: "0", or digits without a leading zero, at most
/// 4294967294.
fn array_index(key: &str) -> Option<u32> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 10 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if bytes.len() > 1 && bytes[0] == b'0' {
        return None;
    }
    key.parse::<u64>()
        .ok()
        .filter(|index| *index <= 4_294_967_294)
        .and_then(|index| u32::try_from(index).ok())
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// Rust breaks a tie between two shortest digit strings upward; ECMAScript
/// (Number::toString, step 5) takes the even one. A tie means the exact value
/// is the lower candidate followed by a 5, so it has at most 18 significant
/// digits: `m * 2^e` (m odd) is then `m << e` or `m * 5^-e` over a power of
/// ten, both within a u128 (beyond, the exact value has 22 digits or more).
fn even_tie(value: f64, digits: &str, exponent: i32) -> Option<String> {
    let last = digits.bytes().last()?;
    if (last - b'0').is_multiple_of(2) {
        return None;
    }
    let bits = value.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1 << 52) - 1);
    let (mut mantissa, mut power) = if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1 << 52), biased - 1075)
    };
    let zeros = mantissa.trailing_zeros();
    mantissa >>= zeros;
    power += zeros as i32;
    let exact = match power {
        0..=70 => u128::from(mantissa) << power,
        -30..=-1 => u128::from(mantissa) * 5u128.pow(power.unsigned_abs()),
        _ => return None,
    };
    let mut lower = digits.as_bytes().to_vec();
    *lower.last_mut()? -= 1;
    let lower = String::from_utf8(lower).ok()?;
    if exact.to_string() != format!("{lower}5") {
        return None;
    }
    let reparsed: f64 = format!("{}.{}e{exponent}", &lower[..1], &lower[1..])
        .parse()
        .ok()?;
    (reparsed == value).then_some(lower)
}

/// `Number.prototype.toString` for a finite double (`JSON.stringify` prints
/// `null` for the non-finite ones, which `JSON.parse` never yields).
pub fn js_number(value: f64) -> String {
    if !value.is_finite() {
        return "null".to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    // Rust's `{:e}` gives the shortest round-trip digits: "d.ddde<exp>".
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if let Some(even) = even_tie(value.abs(), &digits, exponent) {
        digits = even;
    }
    let count = digits.len() as i32;
    // The decimal point sits after `point` digits (ECMAScript's n).
    let point = exponent + 1;
    let sign = if value < 0.0 { "-" } else { "" };
    let body = if count <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - count) as usize))
    } else if 0 < point && point <= 21 {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let power = point - 1;
        let power_sign = if power < 0 { "-" } else { "+" };
        let power = power.abs();
        if count == 1 {
            format!("{digits}e{power_sign}{power}")
        } else {
            format!("{}.{}e{power_sign}{power}", &digits[..1], &digits[1..])
        }
    };
    format!("{sign}{body}")
}
