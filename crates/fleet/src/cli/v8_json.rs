//! `JSON.parse` with V8's error messages.
//!
//! `fleet propose` prints `<path> is not JSON: <reason>` where the reason is
//! the message of the `SyntaxError` Node throws. The parser below follows
//! V8's `JsonParser` (token classes, explicit messages, positions in UTF-16
//! code units, `(line L column C)`), and builds the value as `JSON.parse`
//! does: duplicate keys keep their first position with the last value, and
//! integral numbers stay integers so they serialize without a fraction.

use serde_json::{Map, Number, Value};

/// How many characters of the source V8 quotes around an unexpected token.
const CONTEXT: usize = 10;
const MIN_SOURCE_FOR_CONTEXT: usize = CONTEXT * 2 + 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token {
    Eos,
    Number,
    Str,
    LBrace,
    RBrace,
    LBrack,
    RBrack,
    Colon,
    Comma,
    True,
    False,
    Null,
    Space,
    Illegal,
}

struct Parser<'a> {
    units: &'a [u16],
    pos: usize,
}

type Fail<T> = Result<T, String>;

/// `JSON.parse(text)`: the value, or the message of V8's `SyntaxError`.
pub fn parse(text: &str) -> Result<Value, String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut parser = Parser {
        units: &units,
        pos: 0,
    };
    let value = parser.value()?;
    parser.skip_space();
    if parser.pos != units.len() {
        return Err(parser.explicit(parser.pos, "Unexpected non-whitespace character after JSON"));
    }
    Ok(value)
}

impl Parser<'_> {
    fn unit(&self, pos: usize) -> Option<u16> {
        self.units.get(pos).copied()
    }

    fn token(&self, pos: usize) -> Token {
        let Some(unit) = self.unit(pos) else {
            return Token::Eos;
        };
        match unit {
            0x22 => Token::Str,
            0x2d | 0x30..=0x39 => Token::Number,
            0x7b => Token::LBrace,
            0x7d => Token::RBrace,
            0x5b => Token::LBrack,
            0x5d => Token::RBrack,
            0x3a => Token::Colon,
            0x2c => Token::Comma,
            0x74 => Token::True,
            0x66 => Token::False,
            0x6e => Token::Null,
            0x20 | 0x09 | 0x0a | 0x0d => Token::Space,
            _ => Token::Illegal,
        }
    }

    fn skip_space(&mut self) {
        while self.token(self.pos) == Token::Space {
            self.pos += 1;
        }
    }

    /// `(line, column)` of `pos`; `\r\n` is one line break.
    fn location(&self, pos: usize) -> (usize, usize) {
        let mut line = 1;
        let mut last_break = 0;
        let mut cursor = 0;
        while cursor < pos {
            if self.unit(cursor) == Some(0x0d)
                && cursor + 1 < pos
                && self.unit(cursor + 1) == Some(0x0a)
            {
                cursor += 1;
            }
            if matches!(self.unit(cursor), Some(0x0d | 0x0a)) {
                line += 1;
                last_break = cursor + 1;
            }
            cursor += 1;
        }
        (line, 1 + cursor - last_break)
    }

    /// A message V8 names explicitly (`head` runs up to ` at position`).
    fn explicit(&self, pos: usize, head: &str) -> String {
        let (line, column) = self.location(pos);
        format!("{head} at position {pos} (line {line} column {column})")
    }

    /// The generic message for the token at `pos`.
    fn unexpected(&self, pos: usize) -> String {
        match self.token(pos) {
            Token::Eos => "Unexpected end of JSON input".to_string(),
            Token::Number => self.explicit(pos, "Unexpected number in JSON"),
            Token::Str => self.explicit(pos, "Unexpected string in JSON"),
            _ => self.unexpected_token(pos),
        }
    }

    fn unexpected_token(&self, pos: usize) -> String {
        let length = self.units.len();
        let slice = |from: usize, to: usize| String::from_utf16_lossy(&self.units[from..to]);
        let whole = slice(0, length);
        if matches!(
            whole.as_str(),
            "NaN" | "Infinity" | "undefined" | "[object Object]"
        ) {
            return format!("\"{whole}\" is not valid JSON");
        }
        let token = slice(pos, pos + 1);
        if length < MIN_SOURCE_FOR_CONTEXT {
            format!("Unexpected token '{token}', \"{whole}\" is not valid JSON")
        } else if pos < CONTEXT {
            format!(
                "Unexpected token '{token}', \"{}\"... is not valid JSON",
                slice(0, pos + CONTEXT)
            )
        } else if pos < length - CONTEXT {
            format!(
                "Unexpected token '{token}', ...\"{}\"... is not valid JSON",
                slice(pos - CONTEXT, pos + CONTEXT)
            )
        } else {
            format!(
                "Unexpected token '{token}', ...\"{}\" is not valid JSON",
                slice(pos - CONTEXT, length)
            )
        }
    }

    fn value(&mut self) -> Fail<Value> {
        self.skip_space();
        match self.token(self.pos) {
            Token::Str => self.string().map(Value::String),
            Token::Number => self.number(),
            Token::LBrace => self.object(),
            Token::LBrack => self.array(),
            Token::True => self.literal("true", Value::Bool(true)),
            Token::False => self.literal("false", Value::Bool(false)),
            Token::Null => self.literal("null", Value::Null),
            _ => Err(self.unexpected(self.pos)),
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> Fail<Value> {
        for (offset, expected) in word.bytes().enumerate() {
            if self.unit(self.pos + offset) != Some(u16::from(expected)) {
                return Err(self.unexpected(self.pos + offset));
            }
        }
        self.pos += word.len();
        Ok(value)
    }

    fn object(&mut self) -> Fail<Value> {
        self.pos += 1;
        self.skip_space();
        let mut map = Map::new();
        if self.token(self.pos) == Token::RBrace {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        let mut head = "Expected property name or '}' in JSON";
        loop {
            self.skip_space();
            if self.token(self.pos) != Token::Str {
                return Err(self.explicit(self.pos, head));
            }
            let key = self.string()?;
            self.skip_space();
            if self.token(self.pos) != Token::Colon {
                return Err(self.explicit(self.pos, "Expected ':' after property name in JSON"));
            }
            self.pos += 1;
            let value = self.value()?;
            map.insert(key, value);
            self.skip_space();
            match self.token(self.pos) {
                Token::Comma => {
                    self.pos += 1;
                    head = "Expected double-quoted property name in JSON";
                }
                Token::RBrace => {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                _ => {
                    return Err(
                        self.explicit(self.pos, "Expected ',' or '}' after property value in JSON")
                    );
                }
            }
        }
    }

    fn array(&mut self) -> Fail<Value> {
        self.pos += 1;
        self.skip_space();
        let mut items = Vec::new();
        if self.token(self.pos) == Token::RBrack {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_space();
            match self.token(self.pos) {
                Token::Comma => self.pos += 1,
                Token::RBrack => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => {
                    return Err(
                        self.explicit(self.pos, "Expected ',' or ']' after array element in JSON")
                    );
                }
            }
        }
    }

    fn string(&mut self) -> Fail<String> {
        self.pos += 1;
        let mut units: Vec<u16> = Vec::new();
        loop {
            let Some(unit) = self.unit(self.pos) else {
                return Err(self.explicit(self.pos, "Unterminated string in JSON"));
            };
            match unit {
                0x22 => {
                    self.pos += 1;
                    return Ok(String::from_utf16_lossy(&units));
                }
                0x5c => {
                    self.pos += 1;
                    let Some(escape) = self.unit(self.pos) else {
                        return Err(self.unexpected(self.pos));
                    };
                    let plain = match escape {
                        0x22 => Some(0x22),
                        0x5c => Some(0x5c),
                        0x2f => Some(0x2f),
                        0x62 => Some(0x08),
                        0x66 => Some(0x0c),
                        0x6e => Some(0x0a),
                        0x72 => Some(0x0d),
                        0x74 => Some(0x09),
                        _ => None,
                    };
                    if let Some(plain) = plain {
                        units.push(plain);
                        self.pos += 1;
                    } else if escape == 0x75 {
                        self.pos += 1;
                        let mut code = 0u16;
                        for _ in 0..4 {
                            let digit = self
                                .unit(self.pos)
                                .and_then(|unit| char::from_u32(u32::from(unit)))
                                .and_then(|character| character.to_digit(16));
                            let Some(digit) = digit else {
                                return Err(self.explicit(self.pos, "Bad Unicode escape in JSON"));
                            };
                            code = code * 16 + digit as u16;
                            self.pos += 1;
                        }
                        units.push(code);
                    } else {
                        return Err(self.explicit(self.pos, "Bad escaped character in JSON"));
                    }
                }
                0..=0x1f => {
                    return Err(
                        self.explicit(self.pos, "Bad control character in string literal in JSON")
                    );
                }
                other => {
                    units.push(other);
                    self.pos += 1;
                }
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while matches!(self.unit(self.pos), Some(0x30..=0x39)) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Fail<Value> {
        let start = self.pos;
        if self.unit(self.pos) == Some(0x2d) {
            self.pos += 1;
            if !matches!(self.unit(self.pos), Some(0x30..=0x39)) {
                return Err(self.explicit(self.pos, "No number after minus sign in JSON"));
            }
        }
        if self.unit(self.pos) == Some(0x30) {
            self.pos += 1;
            if matches!(self.unit(self.pos), Some(0x30..=0x39)) {
                return Err(self.unexpected(self.pos));
            }
        } else {
            self.digits();
        }
        if self.unit(self.pos) == Some(0x2e) {
            self.pos += 1;
            if self.digits() == 0 {
                return Err(self.explicit(self.pos, "Unterminated fractional number in JSON"));
            }
        }
        if matches!(self.unit(self.pos), Some(0x65 | 0x45)) {
            self.pos += 1;
            if matches!(self.unit(self.pos), Some(0x2b | 0x2d)) {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return Err(self.explicit(self.pos, "Exponent part is missing a number in JSON"));
            }
        }
        let text = String::from_utf16_lossy(&self.units[start..self.pos]);
        Ok(number_value(text.parse::<f64>().unwrap_or(f64::NAN)))
    }
}

/// A double as `JSON.parse` yields it, kept an integer when it is whole.
fn number_value(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 9.0e15 {
        return Value::Number(Number::from(value as i64));
    }
    // JS turns an out-of-range literal into Infinity, which serializes null.
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}
