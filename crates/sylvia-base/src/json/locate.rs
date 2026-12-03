//! The JSON locator: one pass over the text that finds the first reason it is refused and where,
//! without building any value. `serde_json` reads the values afterwards (`super::read`).
//!
//! Sylvia shows these reasons to the model when a tool call's arguments are not JSON
//! (`provider_tool_arguments_invalid_json` carries the reason, line, column and position), and in
//! the refusals of files authors and players edit. Their wording and positions are fixed in 0.4.2,
//! so the rules below are exact. Positions count characters (Unicode scalar values) from 0.
//!
//! Text is read as one value with optional whitespace (space, tab, line feed, carriage return)
//! around it. The first rule broken gives the refusal:
//!
//! | Reason | Position |
//! | --- | --- |
//! | `Unexpected UTF-8 BOM (decode using utf-8-sig)` | 0, when the text starts with U+FEFF |
//! | `Expecting value` | where a value should start but none does |
//! | `Expecting property name enclosed in double quotes` | where an object key should start |
//! | `Expecting ':' delimiter` | after a key |
//! | `Expecting ',' delimiter` | after a member or item that is not followed by `,` or the close |
//! | `Unterminated string starting at` | the opening quote of a string with no closing quote |
//! | `Invalid control character at` | a character below U+0020 inside a string |
//! | `Invalid \escape` | the backslash of an escape other than `"\/bfnrtu` |
//! | `Invalid \uXXXX escape` | the `u` of a `\u` escape whose four hex digits are cut off by the end of the text or are not hex (the low half of a surrogate pair too) |
//! | `Extra data` | the first character after the value and its whitespace |
//!
//! A trailing comma before `]` gives `Expecting value`, before `}` the property-name reason. A
//! number is `-`, then `0` or a digit run not starting with `0`, then an optional `.` with at
//! least one digit, then an optional `e`/`E` with an optional sign and at least one digit; an
//! exponent or fraction without its digits ends the number before it. `NaN`, `Infinity` and
//! `-Infinity` are read as non-finite numbers, or refused when the caller refuses them.
//!
//! Then, in the order the pass meets them:
//! - a refused constant, where it stands;
//! - a key repeated in one object, when that object closes (the first repeated key in member
//!   order), when the caller refuses duplicates.
//!
//! What JSON allows but a `serde_json` value cannot hold is refused only when nothing above
//! applies: integers outside `i64`/`u64` and an escaped lone surrogate. Nesting of 128 levels or
//! more stops the pass where it starts (`docs/rust-port/differences.md` rows 1, 3 and 4).

use super::read::HookPolicy;
use std::collections::HashSet;

/// Arrays and objects nested this deep are refused (as `serde_json` would refuse them).
const NESTING_LIMIT: usize = 128;

/// Why the text is refused: a decode reason and its position, a refused constant, or a key
/// repeated in one object.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Refusal {
    Decode(&'static str, usize),
    Constant(&'static str),
    Duplicate(String),
    /// Nested 128 levels or more.
    TooDeep,
}

/// Text the locator accepted.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Located {
    /// The character index after the value (a raw read leaves what follows alone).
    pub end: usize,
    /// A number overflowed to infinity, or an accepted `NaN`/`Infinity` is part of the value
    /// (a repeated key's replaced value no longer counts).
    pub non_finite: bool,
    /// The first part of the value `serde_json` cannot hold, if any.
    pub unsupported: Option<String>,
    /// Byte ranges `serde_json` must read differently, with their replacement: a non-finite
    /// number becomes `null` (its place is then known from `non_finite`), and `-0` the integer `0`.
    pub rewrites: Vec<(usize, usize, &'static str)>,
}

/// Locate `text` read whole (`raw` false: whitespace around the value, a leading BOM refused) or
/// one value at its very start (`raw` true: no whitespace skipped first, anything after it left).
pub(super) fn locate(text: &str, policy: HookPolicy, raw: bool) -> Result<Located, Refusal> {
    let chars: Vec<char> = text.chars().collect();
    let mut offsets: Vec<usize> = text.char_indices().map(|(offset, _)| offset).collect();
    offsets.push(text.len());
    let mut scanner = Scanner { s: &chars, offsets: &offsets, policy, located: Located::default() };
    if !raw && chars.first() == Some(&'\u{feff}') {
        return Err(Refusal::Decode("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let start = if raw { 0 } else { scanner.skip_whitespace(0) };
    let (end, non_finite) = scanner.value(start, 0)?;
    let end = if raw {
        end
    } else {
        let after = scanner.skip_whitespace(end);
        if after != chars.len() {
            return Err(Refusal::Decode("Extra data", after));
        }
        after
    };
    let mut located = scanner.located;
    located.end = end;
    located.non_finite = non_finite > 0;
    Ok(located)
}

/// One line-and-column pair for a refusal at character `position` of `text`: the line counts
/// line feeds before it, from 1; the column counts characters since the last one, from 1.
pub(super) fn line_and_column(text: &str, position: usize) -> (usize, usize) {
    let mut line = 1;
    let mut last_newline = None;
    for (index, character) in text.chars().take(position).enumerate() {
        if character == '\n' {
            line += 1;
            last_newline = Some(index);
        }
    }
    let column = match last_newline {
        Some(newline) => position - newline,
        None => position + 1,
    };
    (line, column)
}

/// How a step failed: no value where one should be (`Expecting value` at that position), or a
/// refusal.
enum Failure {
    NoValue(usize),
    Refused(Refusal),
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Failure::Refused(refusal)
    }
}

impl From<Failure> for Refusal {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::NoValue(position) => Refusal::Decode("Expecting value", position),
            Failure::Refused(refusal) => refusal,
        }
    }
}

/// The character index after a scanned value, and how many non-finite numbers it holds.
type Scanned = Result<(usize, usize), Failure>;

struct Scanner<'a> {
    s: &'a [char],
    offsets: &'a [usize],
    policy: HookPolicy,
    located: Located,
}

fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

impl Scanner<'_> {
    fn at(&self, index: usize) -> Option<char> {
        self.s.get(index).copied()
    }

    fn skip_whitespace(&self, mut index: usize) -> usize {
        while self.at(index).is_some_and(is_whitespace) {
            index += 1;
        }
        index
    }

    fn starts_with(&self, index: usize, word: &str) -> bool {
        word.chars().enumerate().all(|(offset, c)| self.at(index + offset) == Some(c))
    }

    fn unsupported(&mut self, reason: String) {
        self.located.unsupported.get_or_insert(reason);
    }

    fn rewrite(&mut self, start: usize, end: usize, with: &'static str) {
        self.located.rewrites.push((self.offsets[start], self.offsets[end], with));
    }

    /// `NaN`, `Infinity` or `-Infinity` from `start` to `end`: refused, or read as non-finite.
    fn constant(&mut self, literal: &'static str, start: usize, end: usize) -> Scanned {
        if self.policy.refuse_constants {
            return Err(Refusal::Constant(literal).into());
        }
        self.rewrite(start, end, "null");
        Ok((end, 1))
    }

    /// The value at `index`.
    fn value(&mut self, index: usize, depth: usize) -> Scanned {
        let Some(c) = self.at(index) else { return Err(Failure::NoValue(index)) };
        let length = self.s.len();
        match c {
            '"' => return Ok((self.string(index + 1, None)?, 0)),
            '{' | '[' if depth + 1 >= NESTING_LIMIT => {
                return Err(Refusal::TooDeep.into());
            }
            '{' => return self.object(index + 1, depth + 1),
            '[' => return self.array(index + 1, depth + 1),
            // Each literal needs one more character after it, or it is read as a number.
            'n' if index + 3 < length && self.starts_with(index, "null") => return Ok((index + 4, 0)),
            't' if index + 3 < length && self.starts_with(index, "true") => return Ok((index + 4, 0)),
            'f' if index + 4 < length && self.starts_with(index, "false") => return Ok((index + 5, 0)),
            'N' if index + 2 < length && self.starts_with(index, "NaN") => {
                return self.constant("NaN", index, index + 3)
            }
            'I' if index + 7 < length && self.starts_with(index, "Infinity") => {
                return self.constant("Infinity", index, index + 8)
            }
            '-' if index + 8 < length && self.starts_with(index, "-Infinity") => {
                return self.constant("-Infinity", index, index + 9)
            }
            _ => {}
        }
        self.number(index)
    }

    /// A number at `start`.
    fn number(&mut self, start: usize) -> Scanned {
        let Some(last) = self.s.len().checked_sub(1) else { return Err(Failure::NoValue(start)) };
        let digit = |index: usize| self.at(index).is_some_and(|c| c.is_ascii_digit());
        let mut index = start;
        let mut is_float = false;
        if self.at(index) == Some('-') {
            index += 1;
            if index > last {
                return Err(Failure::NoValue(start));
            }
        }
        match self.at(index) {
            Some('1'..='9') => {
                index += 1;
                while index <= last && digit(index) {
                    index += 1;
                }
            }
            Some('0') => index += 1,
            _ => return Err(Failure::NoValue(start)),
        }
        if index < last && self.at(index) == Some('.') && digit(index + 1) {
            is_float = true;
            index += 2;
            while index <= last && digit(index) {
                index += 1;
            }
        }
        if index < last && matches!(self.at(index), Some('e' | 'E')) {
            let exponent = index;
            index += 1;
            if index < last && matches!(self.at(index), Some('-' | '+')) {
                index += 1;
            }
            while index <= last && digit(index) {
                index += 1;
            }
            if digit(index - 1) {
                is_float = true;
            } else {
                index = exponent;
            }
        }
        let token: String = self.s[start..index].iter().collect();
        if is_float {
            if !token.parse::<f64>().is_ok_and(f64::is_finite) {
                self.rewrite(start, index, "null");
                return Ok((index, 1));
            }
        } else if token == "-0" {
            self.rewrite(start, index, "0");
        } else if token.parse::<i64>().is_err() && token.parse::<u64>().is_err() {
            self.unsupported(format!("integer {token} is outside the supported 64-bit range"));
        }
        Ok((index, 0))
    }

    /// A string whose opening quote is just before `end`; the index after its closing quote.
    /// With `key`, the string's text is collected there.
    fn string(&mut self, mut end: usize, mut key: Option<&mut String>) -> Result<usize, Failure> {
        let begin = end - 1;
        let length = self.s.len();
        loop {
            let mut next = end;
            let mut c = '\0';
            while next < length {
                c = self.s[next];
                if c == '"' || c == '\\' {
                    break;
                }
                if c <= '\u{1f}' {
                    return Err(Refusal::Decode("Invalid control character at", next).into());
                }
                next += 1;
            }
            if next >= length {
                return Err(Refusal::Decode("Unterminated string starting at", begin).into());
            }
            if let Some(key) = key.as_deref_mut() {
                key.extend(&self.s[end..next]);
            }
            next += 1;
            if c == '"' {
                return Ok(next);
            }
            if next == length {
                return Err(Refusal::Decode("Unterminated string starting at", begin).into());
            }
            let escape = self.s[next];
            if escape != 'u' {
                end = next + 1;
                let character = match escape {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    _ => return Err(Refusal::Decode("Invalid \\escape", end - 2).into()),
                };
                if let Some(key) = key.as_deref_mut() {
                    key.push(character);
                }
                continue;
            }
            next += 1;
            end = next + 4;
            if end >= length {
                return Err(Refusal::Decode("Invalid \\uXXXX escape", next - 1).into());
            }
            let mut code = self.hex(next, end)?;
            next = end;
            // A high surrogate may be followed by an escaped low one.
            if (0xd800..=0xdbff).contains(&code)
                && end + 6 < length
                && self.s[next] == '\\'
                && self.s[next + 1] == 'u'
            {
                let low = self.hex(next + 2, end + 6)?;
                if (0xdc00..=0xdfff).contains(&low) {
                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                    end += 6;
                }
            }
            // A lone surrogate cannot be in a Rust string: a key holding one names it as U+FFFD.
            let character = char::from_u32(code).unwrap_or_else(|| {
                self.unsupported("lone surrogate in hex escape".into());
                char::REPLACEMENT_CHARACTER
            });
            if let Some(key) = key.as_deref_mut() {
                key.push(character);
            }
        }
    }

    /// Four hex digits from `start` to `end`.
    fn hex(&self, start: usize, end: usize) -> Result<u32, Failure> {
        let mut code = 0;
        for character in &self.s[start..end] {
            let Some(value) = character.to_digit(16) else {
                return Err(Refusal::Decode("Invalid \\uXXXX escape", end - 5).into());
            };
            code = (code << 4) | value;
        }
        Ok(code)
    }

    /// An object whose `{` is just before `index`.
    fn object(&mut self, index: usize, depth: usize) -> Scanned {
        let mut index = self.skip_whitespace(index);
        // Each key's non-finite count; a repeated key keeps only its last value's.
        let mut members: Vec<(String, usize)> = Vec::new();
        if self.at(index) != Some('}') {
            loop {
                if self.at(index) != Some('"') {
                    return Err(
                        Refusal::Decode("Expecting property name enclosed in double quotes", index).into()
                    );
                }
                let mut key = String::new();
                let after = self.string(index + 1, Some(&mut key))?;
                index = self.skip_whitespace(after);
                if self.at(index) != Some(':') {
                    return Err(Refusal::Decode("Expecting ':' delimiter", index).into());
                }
                index = self.skip_whitespace(index + 1);
                let (after, non_finite) = self.value(index, depth)?;
                members.push((key, non_finite));
                index = self.skip_whitespace(after);
                if self.at(index) == Some('}') {
                    break;
                }
                if self.at(index) != Some(',') {
                    return Err(Refusal::Decode("Expecting ',' delimiter", index).into());
                }
                index = self.skip_whitespace(index + 1);
            }
        }
        let mut seen = HashSet::new();
        let mut counts = std::collections::HashMap::new();
        for (key, non_finite) in members {
            if !seen.insert(key.clone()) && self.policy.refuse_duplicates {
                return Err(Refusal::Duplicate(key).into());
            }
            counts.insert(key, non_finite);
        }
        Ok((index + 1, counts.values().sum()))
    }

    /// An array whose `[` is just before `index`.
    fn array(&mut self, index: usize, depth: usize) -> Scanned {
        let mut index = self.skip_whitespace(index);
        let mut count = 0;
        if self.at(index) != Some(']') {
            loop {
                let (after, non_finite) = self.value(index, depth)?;
                count += non_finite;
                index = self.skip_whitespace(after);
                if self.at(index) == Some(']') {
                    break;
                }
                if self.at(index) != Some(',') {
                    return Err(Refusal::Decode("Expecting ',' delimiter", index).into());
                }
                index = self.skip_whitespace(index + 1);
            }
        }
        Ok((index + 1, count))
    }
}
