//! Python literals in the recorded vectors, read as JSON (#628, differences rows VPR3 and VPR4).
//!
//! The Python reference wrote some values with `str()`/`repr()` (`{'total': 7}`, `None`,
//! `True`); Sylvia now writes the value's JSON (`{"total":7}`, nothing, `true`). These helpers
//! turn a recorded Python literal into Sylvia's form, so a test can check that only the notation
//! changed.

#![allow(dead_code, reason = "each test binary uses only part of this shared module")]

use serde_json::{Map, Value};

/// `text` read as a Python literal (dict, list, str, int, float, `None`, `True`, `False`), or
/// `None` when it is not one.
pub fn parse(text: &str) -> Option<Value> {
    let mut reader = Reader { chars: text.chars().collect(), at: 0 };
    let value = reader.value()?;
    reader.space();
    (reader.at == reader.chars.len()).then_some(value)
}

/// Sylvia's text for a recorded Python `str()`: a dict or list literal becomes its compact JSON;
/// `Error code: N - <literal>` keeps its prefix. Anything else is returned as it is.
pub fn as_sylvia_text(recorded: &str) -> String {
    match recorded {
        "None" => return String::new(),
        "True" => return "true".into(),
        "False" => return "false".into(),
        _ => {}
    }
    if let Some((prefix, rest)) = recorded.split_once(" - ") {
        if prefix.starts_with("Error code: ") {
            if let Some(value @ (Value::Object(_) | Value::Array(_))) = parse(rest) {
                return format!("{prefix} - {value}");
            }
        }
    }
    if let Some(value @ (Value::Object(_) | Value::Array(_))) = parse(recorded) {
        return value.to_string();
    }
    // `message: <literal>`, such as `role: 'narrator'`.
    if let Some((prefix, rest)) = recorded.rsplit_once(": ") {
        if let Some(value) = parse(rest) {
            return format!("{prefix}: {value}");
        }
    }
    recorded.to_owned()
}

/// `value` with every string that holds a dict or list literal replaced by [`as_sylvia_text`].
pub fn strings_as_sylvia_text(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(as_sylvia_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(strings_as_sylvia_text).collect()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(key, item)| (key.clone(), strings_as_sylvia_text(item))).collect())
        }
        other => other.clone(),
    }
}

struct Reader {
    chars: Vec<char>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, expected: char) -> Option<()> {
        self.space();
        (self.peek()? == expected).then(|| self.at += 1)
    }

    fn word(&mut self, word: &str) -> bool {
        let end = self.at + word.chars().count();
        if end <= self.chars.len() && self.chars[self.at..end].iter().copied().eq(word.chars()) {
            self.at = end;
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Option<Value> {
        self.space();
        match self.peek()? {
            '{' => self.dict(),
            '[' => self.list(),
            '\'' | '"' => self.string().map(Value::String),
            _ if self.word("None") => Some(Value::Null),
            _ if self.word("True") => Some(Value::Bool(true)),
            _ if self.word("False") => Some(Value::Bool(false)),
            _ => self.number(),
        }
    }

    fn dict(&mut self) -> Option<Value> {
        self.eat('{')?;
        let mut map = Map::new();
        self.space();
        if self.peek() == Some('}') {
            self.at += 1;
            return Some(Value::Object(map));
        }
        loop {
            self.space();
            let key = self.string()?;
            self.eat(':')?;
            let value = self.value()?;
            map.insert(key, value);
            self.space();
            match self.peek()? {
                ',' => self.at += 1,
                '}' => {
                    self.at += 1;
                    return Some(Value::Object(map));
                }
                _ => return None,
            }
        }
    }

    fn list(&mut self) -> Option<Value> {
        self.eat('[')?;
        let mut items = Vec::new();
        self.space();
        if self.peek() == Some(']') {
            self.at += 1;
            return Some(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.space();
            match self.peek()? {
                ',' => self.at += 1,
                ']' => {
                    self.at += 1;
                    return Some(Value::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        let quote = self.peek().filter(|c| *c == '\'' || *c == '"')?;
        self.at += 1;
        let mut out = String::new();
        loop {
            let c = self.peek()?;
            self.at += 1;
            match c {
                c if c == quote => return Some(out),
                '\\' => {
                    let escaped = self.peek()?;
                    self.at += 1;
                    match escaped {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        '\\' | '\'' | '"' => out.push(escaped),
                        'x' | 'u' | 'U' => {
                            let width = match escaped {
                                'x' => 2,
                                'u' => 4,
                                _ => 8,
                            };
                            let digits: String = self.chars.get(self.at..self.at + width)?.iter().collect();
                            self.at += width;
                            out.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
                        }
                        _ => return None,
                    }
                }
                c => out.push(c),
            }
        }
    }

    fn number(&mut self) -> Option<Value> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')) {
            self.at += 1;
        }
        let text: String = self.chars[start..self.at].iter().collect();
        if text.is_empty() {
            return None;
        }
        if let Ok(whole) = text.parse::<i64>() {
            return Some(Value::from(whole));
        }
        text.parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number)
    }
}

/// Whether `ours` is `python` with Python's exception text for a wrong-shape value replaced by
/// Sylvia's fault text (differences row VPR9): the same message up to where Python's exception
/// text starts, then a Sylvia fault (`a JSON list is not an object`, `no field "content"`, ...).
pub fn fault_matches(ours: &str, python: &str) -> bool {
    if ours == python {
        return true;
    }
    let python_fault = [
        "string indices must be",
        "sequence item ",
        "unhashable type",
        "can only concatenate",
        "unsupported operand",
        "'<=' not supported",
        "argument of type",
        "Header value must",
        "invalid literal",
        "int() argument",
        "cannot convert float",
    ];
    let start = python_fault
        .iter()
        .filter_map(|pattern| python.find(pattern))
        .chain(python.find("' object ").and_then(|end| python[..end].rfind('\'')))
        .min()
        .or_else(|| {
            // A KeyError: the missing key's repr, alone or after the wrapper's ": ".
            let start = python.rfind(": ").map_or(0, |at| at + 2);
            let tail = &python[start..];
            (tail.len() >= 2 && tail.starts_with('\'') && tail.ends_with('\'')).then_some(start)
        });
    let Some(start) = start else { return false };
    let Some(rest) = ours.strip_prefix(&python[..start]) else { return false };
    [
        "a JSON ",
        "item ",
        "text cannot",
        "a list cannot",
        "a header value",
        "no field ",
        "a provider",
        "Provider usage",
    ]
    .iter()
    .any(|sylvia| rest.starts_with(sylvia))
}
