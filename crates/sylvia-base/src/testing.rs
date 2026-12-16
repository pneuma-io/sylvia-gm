//! Test helpers every crate's tests share.
//!
//! [`assert_same_json`] compares JSON values and the key order in every object. `serde_json`'s
//! `==` ignores order (with `preserve_order` a map is an `IndexMap`, whose `==` ignores it), yet
//! a model or a client reads that order. The comparison is on the serialized text, so it also
//! tells an integer from a float of the same value (`1` and `1.0`).

use crate::Json;
use serde_json::json;
use std::fmt::Display;

/// How many of the file's next characters must follow an inserted run in the served text.
const INSERTION_MATCH: usize = 64;

/// What a WebUI host added to a checkout file it serves: the inserted runs in order, each with
/// where it goes (`line`, the text of the file's line at the insertion point, its 1-based
/// `occurrence` among the file's identical lines, and the character `column` in it) and its
/// `text`. `None` unless `served` is exactly `file` with text inserted: removing the inserted
/// runs must give the file back character for character. Runs closer together than
/// [`INSERTION_MATCH`] characters of the file are not told apart and also give `None`, so such a
/// body is recorded whole (the hosts insert at `<html`, `</head>` and the panel-workspace script,
/// hundreds of lines apart).
///
/// Recordings keep these insertions instead of the served bytes, so the host's own edits (the
/// WebUI bridge scripts, the mobile stylesheet, the remote attribute) are compared exactly
/// while the frontend files themselves can change.
pub fn frontend_insertions(file: &str, served: &str) -> Option<Json> {
    let file: Vec<char> = file.chars().collect();
    let served: Vec<char> = served.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    let mut runs: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
    while j < file.len() {
        if i < served.len() && served[i] == file[j] {
            i += 1;
            j += 1;
            continue;
        }
        // The shortest run after which the served text continues as the file does.
        let want = &file[j..(j + INSERTION_MATCH).min(file.len())];
        let length = (1..=served.len() - i).find(|&length| served[i + length..].starts_with(want))?;
        // Matching first finds a run rotated past the characters it shares with the file
        // (`link …>\n<` at `</head>`'s `/`). Move it back as far as its line allows, which
        // puts it where the text was inserted (`<link …>\n` before `</head>`).
        let line_start = file[..j].iter().rposition(|c| *c == '\n').map_or(0, |index| index + 1);
        let (mut at, mut start, mut end) = (j, i, i + length);
        while at > line_start && served[start - 1] == served[end - 1] {
            at -= 1;
            start -= 1;
            end -= 1;
        }
        runs.push((at, start..end));
        i += length;
    }
    if i < served.len() {
        runs.push((j, i..served.len()));
    }
    // Strict: the served text without the inserted runs is the file.
    let mut kept = Vec::with_capacity(file.len());
    let mut next = 0;
    for (_, range) in &runs {
        kept.extend_from_slice(&served[next..range.start]);
        next = range.end;
    }
    kept.extend_from_slice(&served[next..]);
    if kept != file {
        return None;
    }
    let starts: Vec<usize> = std::iter::once(0)
        .chain(file.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(index, _)| index + 1))
        .collect();
    let line_text = |index: usize| -> String {
        let end = starts.get(index + 1).map_or(file.len(), |next| next - 1);
        file[starts[index]..end].iter().collect()
    };
    let inserted = runs
        .into_iter()
        .map(|(at, range)| {
            let index = starts.partition_point(|start| *start <= at) - 1;
            let line = line_text(index);
            let occurrence = 1 + (0..index).filter(|earlier| line_text(*earlier) == line).count();
            json!({
                "line": line,
                "occurrence": occurrence,
                "column": at - starts[index],
                "text": served[range].iter().collect::<String>(),
            })
        })
        .collect();
    Some(Json::Array(inserted))
}

/// How much of a value a failure message shows.
const SHOWN: usize = 300;

/// Panic with the first difference unless `found` and `expected` serialize to the same text:
/// the same values, with every object's keys in the same order.
#[track_caller]
pub fn assert_same_json(found: &Json, expected: &Json, label: impl Display) {
    if let Some(difference) = json_difference(found, expected) {
        panic!("{label}: {difference}");
    }
}

/// The first difference between two JSON values as their serialized texts see it, with its
/// path (`$`, `.key`, `[index]`), or `None` when the texts are the same.
pub fn json_difference(found: &Json, expected: &Json) -> Option<String> {
    let difference = first_difference(found, expected, "$");
    if difference.is_none() && text(found) != text(expected) {
        // Every value matched, so the texts cannot differ; kept so the helper never hides one.
        return Some(format!(
            "the serialized texts differ: found {}, expected {}",
            shown(found),
            shown(expected)
        ));
    }
    difference
}

fn text(value: &Json) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn shown(value: &Json) -> String {
    let text = text(value);
    match text.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    }
}

fn keys(map: &serde_json::Map<String, Json>) -> Vec<&str> {
    map.keys().map(String::as_str).collect()
}

fn first_difference(found: &Json, expected: &Json, path: &str) -> Option<String> {
    match (found, expected) {
        (Json::Object(found), Json::Object(expected)) => {
            let (found_keys, expected_keys) = (keys(found), keys(expected));
            if found_keys != expected_keys {
                let mut sorted_found = found_keys.clone();
                let mut sorted_expected = expected_keys.clone();
                sorted_found.sort_unstable();
                sorted_expected.sort_unstable();
                let what = if sorted_found == sorted_expected { "key order differs" } else { "keys differ" };
                return Some(format!("at {path}: {what}: found {found_keys:?}, expected {expected_keys:?}"));
            }
            expected
                .iter()
                .find_map(|(key, value)| first_difference(&found[key], value, &format!("{path}.{key}")))
        }
        (Json::Array(found), Json::Array(expected)) => {
            if found.len() != expected.len() {
                return Some(format!(
                    "at {path}: lengths differ: found {}, expected {}",
                    found.len(),
                    expected.len()
                ));
            }
            found.iter().zip(expected).enumerate().find_map(|(index, (found, expected))| {
                first_difference(found, expected, &format!("{path}[{index}]"))
            })
        }
        _ if text(found) == text(expected) => None,
        _ => Some(format!("at {path}: found {}, expected {}", shown(found), shown(expected))),
    }
}

/// Whether `filled` is `template` with each `{path}` placeholder replaced by some text, where a
/// path is dot-separated identifiers as runtime templates write them.
pub fn fills_template(template: &str, filled: &str) -> bool {
    // The fixed text between placeholders, in order.
    let mut fixed = vec![String::new()];
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        fixed.last_mut().expect("never empty").push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').filter(|&close| placeholder_path(&after[..close])) {
            Some(close) => {
                fixed.push(String::new());
                rest = &after[close + 1..];
            }
            None => {
                fixed.last_mut().expect("never empty").push('{');
                rest = after;
            }
        }
    }
    fixed.last_mut().expect("never empty").push_str(rest);
    let (first, last) = (&fixed[0], &fixed[fixed.len() - 1]);
    if fixed.len() < 2 || !filled.starts_with(first.as_str()) || !filled.ends_with(last.as_str()) {
        return false;
    }
    let Some(mut left) = filled.get(first.len()..filled.len() - last.len()) else { return false };
    for part in &fixed[1..fixed.len() - 1] {
        match left.find(part.as_str()) {
            Some(at) => left = &left[at + part.len()..],
            None => return false,
        }
    }
    true
}

fn placeholder_path(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// Where a recorded text in `expected` kept its `{path}` placeholders as written and the text in
/// `found` at the same place is that template filled in, `found` takes the recorded text, so the
/// two compare equal there and every other difference still shows.
pub fn accept_filled_templates(found: &mut Json, expected: &Json) {
    match (found, expected) {
        (Json::Object(found), Json::Object(expected)) => {
            for (key, value) in found.iter_mut() {
                if let Some(wanted) = expected.get(key) {
                    accept_filled_templates(value, wanted);
                }
            }
        }
        (Json::Array(found), Json::Array(expected)) => {
            for (value, wanted) in found.iter_mut().zip(expected) {
                accept_filled_templates(value, wanted);
            }
        }
        (found @ Json::String(_), Json::String(template)) => {
            if found.as_str().is_some_and(|text| text != template && fills_template(template, text)) {
                *found = Json::String(template.clone());
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Json {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_filled_template_matches_its_recorded_text() {
        assert!(fills_template("{target.name} cannot reach", "Orc cannot reach"));
        assert!(fills_template("{a}/{b} hp", "7/7 hp"));
        assert!(!fills_template("{target.name} cannot reach", "Orc can reach"));
        assert!(!fills_template("no placeholder", "no placeholder at all"));
        assert!(!fills_template("{not a path} left", "x left"));
        let mut found = json!({"reason": "Orc cannot reach", "other": "changed"});
        accept_filled_templates(
            &mut found,
            &json!({"reason": "{target.name} cannot reach", "other": "kept"}),
        );
        assert_eq!(found, json!({"reason": "{target.name} cannot reach", "other": "changed"}));
    }

    #[test]
    fn frontend_insertions_name_each_insertion_by_line_occurrence_and_column() {
        let gap = "<p>Between the insertions, more than the match window apart.</p>\n".repeat(2);
        let file = format!(
            "<html lang=\"en\">\n{gap}<head>\n</head>\n{gap}<div>\n</div>\n<div>\n</div>\n{gap}  <script src=\"panel-workspace.js\"></script>\n"
        );
        let file = file.as_str();
        let served = file
            .replacen("<html", "<html data-webui-remote=\"true\"", 1)
            .replace("</head>", "<link rel=\"stylesheet\" href=\"webui-mobile.css\">\n</head>")
            .replace(
                "<script src=\"panel-workspace.js\">",
                "<script src=\"webui-bridge.js\"></script>\n<script src=\"panel-workspace.js\">",
            )
            .replacen("<div>\n</div>\n<div>\n</div>", "<div>\n</div>\n<div>\n<p>x</p></div>", 1);
        let found = frontend_insertions(file, &served).expect("only insertions");
        assert_same_json(
            &found,
            &json!([
                {"line": "<html lang=\"en\">", "occurrence": 1, "column": 5, "text": " data-webui-remote=\"true\""},
                {"line": "</head>", "occurrence": 1, "column": 0,
                 "text": "<link rel=\"stylesheet\" href=\"webui-mobile.css\">\n"},
                // The second of two identical lines is told apart from the first.
                {"line": "</div>", "occurrence": 2, "column": 0, "text": "<p>x</p>"},
                {"line": "  <script src=\"panel-workspace.js\"></script>", "occurrence": 1, "column": 2,
                 "text": "<script src=\"webui-bridge.js\"></script>\n"},
            ]),
            "insertions",
        );
        assert_same_json(&frontend_insertions(file, file).unwrap(), &json!([]), "unchanged");
        assert_same_json(
            &frontend_insertions("ab\n", "ab\nend").unwrap(),
            &json!([{"line": "", "occurrence": 1, "column": 0, "text": "end"}]),
            "at the end",
        );
    }

    #[test]
    fn frontend_insertions_refuse_anything_but_insertions() {
        let file = "<head>\n</head>\n<body></body>\n";
        // One changed byte, a removed byte, and a reordering are not insertions.
        assert_eq!(frontend_insertions(file, &file.replace("body>", "bodY>")), None);
        assert_eq!(frontend_insertions(file, &file.replacen("\n", "", 1)), None);
        assert_eq!(frontend_insertions(file, "</head>\n<head>\n<body></body>\n"), None);
        // Two runs within the match window are not told apart: the body is recorded whole.
        assert_eq!(frontend_insertions(file, "<head>\nA</head>\nB<body></body>\n"), None);
    }

    #[test]
    fn the_same_value_passes() {
        let value = parsed(r#"{"a": [1, {"b": null, "c": "x"}], "d": 1.5}"#);
        assert_same_json(&value, &value.clone(), "same");
    }

    #[test]
    fn a_swapped_key_fails_where_assert_eq_passes() {
        let found = parsed(r#"{"outer": {"status": "passed", "message": "m"}}"#);
        let expected = parsed(r#"{"outer": {"message": "m", "status": "passed"}}"#);
        // `serde_json`'s `==` is blind to the order.
        assert_eq!(found, expected);
        assert_eq!(
            json_difference(&found, &expected).as_deref(),
            Some(
                r#"at $.outer: key order differs: found ["status", "message"], expected ["message", "status"]"#
            )
        );
        let raised = std::panic::catch_unwind(|| assert_same_json(&found, &expected, "swapped"));
        assert!(raised.is_err());
    }

    #[test]
    fn the_first_difference_has_its_path() {
        let found = parsed(r#"{"a": [1, {"b": 2}], "c": 3}"#);
        let expected = parsed(r#"{"a": [1, {"b": 4}], "c": 3}"#);
        assert_eq!(json_difference(&found, &expected).as_deref(), Some("at $.a[1].b: found 2, expected 4"));
    }

    #[test]
    fn missing_keys_lengths_and_number_kinds_differ() {
        let difference = json_difference(&parsed(r#"{"a": 1}"#), &parsed(r#"{"a": 1, "b": 2}"#));
        assert_eq!(difference.as_deref(), Some(r#"at $: keys differ: found ["a"], expected ["a", "b"]"#));
        let difference = json_difference(&parsed("[1, 2]"), &parsed("[1]"));
        assert_eq!(difference.as_deref(), Some("at $: lengths differ: found 2, expected 1"));
        // `1` and `1.0` are written differently.
        assert_eq!(
            json_difference(&parsed("1"), &parsed("1.0")).as_deref(),
            Some("at $: found 1, expected 1.0")
        );
    }
}
