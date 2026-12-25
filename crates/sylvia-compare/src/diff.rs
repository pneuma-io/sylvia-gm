//! Compare two recordings after removing what is allowed to differ between runs.
//!
//! Three kinds of allowance, all declared in data (the built-in defaults plus a session's own
//! `rules`), never decided in code:
//! - `ignore_keys`: object keys whose values are dropped wherever they appear (durations), or
//!   with `parent/key` only where `key` sits directly in an object stored under `parent`;
//! - `scrub`: regular expressions replaced by a fixed word (timestamps);
//! - `alias`: regular expressions for run-specific identifiers. Each distinct match becomes
//!   `<name:1>`, `<name:2>` in order of first appearance, so two runs still have to agree on
//!   which identifier appears where, just not on its spelling. An alias can be limited to the
//!   values of named keys, so it cannot hide a wrong hash somewhere else;
//! - `volatile_files`: data-folder files whose size and content vary (logs);
//! - `optional_files`: data-folder files whose very presence varies, left out on both sides.
//!   Only for a file nothing reads, such as a replacement an interrupted atomic write leaves;
//! - `ignore_headers_row_8` and `header_name_case_row_40`: the HTTP client's own headers and
//!   header-name case in model requests, which the recordings' client wrote differently;
//! - `canonical_only`: keys naming the JSON formatting a text was written in, of which only
//!   "canonical or not" is compared. The defaults ignore a model request's `body_encoding` and
//!   compare a stored JSON value's `$encoding` this way, because only canonical text is hashed:
//!   the other formattings are not something a player sees (the parsed value still is).
//!
//! Anything not covered by a rule must match exactly.

use regex::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use sylvia_base::Json;

/// What may differ between two runs of the same session.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    /// Keys dropped wherever they appear. `parent/key` drops `key` only directly inside an
    /// object that is itself the value of `parent` (or an item of an array under `parent`).
    pub ignore_keys: Vec<String>,
    /// JSON pointers dropped (exact pointers into the recording).
    pub ignore_pointers: Vec<String>,
    /// Text replaced by a fixed word.
    pub scrub: Vec<Replace>,
    /// Run-specific identifiers numbered by first appearance.
    pub alias: Vec<Alias>,
    /// Regular expressions for data-folder paths whose size and content are not compared.
    pub volatile_files: Vec<String>,
    /// Regular expressions for data-folder paths left out of the comparison entirely, present
    /// or not: only a file no reader ever opens (an interrupted atomic write's replacement).
    pub optional_files: Vec<String>,
    /// Model-request header names the HTTP client sets itself: dropped from each
    /// `model_requests` entry's `headers` on both sides, name compared case-insensitively, a
    /// trailing `*` a prefix. Only the client's own headers belong here; never a blanket ignore.
    pub ignore_headers_row_8: Vec<String>,
    /// Header-name case: the client writes request header names in lowercase, some recordings
    /// hold them as given, and HTTP names are case-insensitive (RFC 9110 §5.1). When set, each
    /// `model_requests` entry's header *names* are lowercased on both sides; values and order
    /// are still compared exactly.
    #[serde(rename = "header_name_case_row_40")]
    pub header_name_case_row_next: bool,
    /// Keys whose value names the JSON formatting that reproduces a recorded text (`$encoding`
    /// of a stored JSON value). Only whether it is `canonical`, the formatting Sylvia hashes,
    /// is compared: every other name becomes `<not canonical>` on both sides. The parsed value
    /// beside it is still compared exactly.
    pub canonical_only: Vec<String>,
}

/// The formatting name `canonical_only` keeps: Sylvia's hashed canonical JSON.
pub const CANONICAL_FORMAT: &str = "canonical";

/// What every other formatting name becomes under `canonical_only`.
pub const NOT_CANONICAL: &str = "<not canonical>";

/// One `scrub` rule.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replace {
    /// Regular expression.
    pub pattern: String,
    /// Replacement text.
    pub with: String,
}

/// One `alias` rule.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alias {
    /// Name used in the placeholder.
    pub name: String,
    /// Regular expression matching one identifier.
    pub pattern: String,
    /// Apply only to values stored under these keys (and to items of arrays under them).
    /// Empty means everywhere, including object keys.
    #[serde(default)]
    pub keys: Vec<String>,
}

impl Rules {
    /// Allowances that hold for every session: wall-clock times and measured durations.
    pub fn defaults() -> Self {
        Self {
            // Measured durations and the epoch stamps of the diagnostics log. `diagnostic_id`
            // too: local diagnostics key their records by wall-clock minute, so two identical
            // refusals share one only within a minute, and a run that crosses a minute between
            // them gives the later one a fresh identity. Its presence is still compared.
            //
            // `body_encoding` names the formatting options of a model request's or a WebUI
            // response's JSON body. The body itself is recorded parsed and compared exactly;
            // its spacing and escaping are not hashed and not seen by a player.
            ignore_keys: vec![
                "duration_ms".into(),
                "elapsed_seconds".into(),
                "first_seen".into(),
                "last_seen".into(),
                "diagnostic_id".into(),
                "body_encoding".into(),
                // The context ledger's journal chain: each record's hash covers the inference
                // identity its reply's native reference carries, a fresh `uuid4` (aliased
                // below), so every head after the first reply differs between runs. The
                // recording's `journal_chain` says instead whether every link holds, worked out
                // on the run (`journal_chain`), and the records themselves are compared aliased.
                "$json/head".into(),
                "$json/previous_head".into(),
            ],
            ignore_pointers: Vec::new(),
            scrub: vec![
                Replace {
                    // ISO 8601 date-times, with or without fraction and zone.
                    pattern: r"\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})?".into(),
                    with: "<time>".into(),
                },
                Replace {
                    // The `Host` header of a model request: the stand-in's port is per run.
                    // Anchored, so only a whole value that is exactly this is replaced.
                    pattern: r"^127\.0\.0\.1:[0-9]{1,5}$".into(),
                    with: "<standin_host>".into(),
                },
            ],
            // `uuid4().hex` identities of diagnostics records and of one owner run. A reply's
            // `diagnostic_id` is ignored above, so only the records' own keys are aliased.
            //
            // The context ledger, which every Game Master turn runs: its journal records'
            // `uuid4().hex` identities, the session messages that carry them, and the inference
            // identity a journaled reply's native reference keeps.
            alias: vec![
                Alias {
                    name: "diagnostic".into(),
                    pattern: "^[0-9a-f]{32}$".into(),
                    keys: vec!["id".into(), "session".into()],
                },
                Alias {
                    name: "journal".into(),
                    pattern: "^[0-9a-f]{32}$".into(),
                    keys: vec!["journal_record_id".into()],
                },
                Alias {
                    name: "journal-message".into(),
                    pattern: "^wire-journal-[0-9a-f]{32}$".into(),
                    keys: vec!["message_id".into()],
                },
                Alias {
                    name: "native-reference".into(),
                    pattern: "^inference-[0-9a-f]{32}$".into(),
                    keys: vec!["response_id".into()],
                },
            ],
            volatile_files: Vec::new(),
            // The diagnostics writer stages each snapshot here and renames it into place, and
            // the owner's shutdown waits ten seconds at most for that last write. A stuck disk can
            // end the run between the two, in any session. Only the next start reads the file, for
            // the lines the log then lacks.
            optional_files: vec![r"^diagnostics/runtime\.pending\.jsonl$".into()],
            ignore_headers_row_8: Vec::new(),
            header_name_case_row_next: false,
            // A stored JSON value's formatting: canonical text is hashed (package identities,
            // payload hashes, locks), so it must stay canonical; any other formatting may change.
            canonical_only: vec!["$encoding".into()],
        }
    }

    /// These rules followed by `other`'s.
    #[must_use]
    pub fn merged(mut self, other: Rules) -> Self {
        self.ignore_keys.extend(other.ignore_keys);
        self.ignore_pointers.extend(other.ignore_pointers);
        self.scrub.extend(other.scrub);
        self.alias.extend(other.alias);
        self.volatile_files.extend(other.volatile_files);
        self.optional_files.extend(other.optional_files);
        self.ignore_headers_row_8.extend(other.ignore_headers_row_8);
        self.header_name_case_row_next |= other.header_name_case_row_next;
        self.canonical_only.extend(other.canonical_only);
        self
    }
}

struct Compiled {
    ignore_keys: Vec<String>,
    ignore_pointers: Vec<String>,
    scrub: Vec<(Regex, String)>,
    alias: Vec<(String, Regex, Vec<String>)>,
    volatile_files: Vec<Regex>,
    optional_files: Vec<Regex>,
    canonical_only: Vec<String>,
}

fn compile(rules: &Rules) -> Result<Compiled, String> {
    let regex =
        |pattern: &str| Regex::new(pattern).map_err(|error| format!("bad rule pattern {pattern}: {error}"));
    Ok(Compiled {
        ignore_keys: rules.ignore_keys.clone(),
        ignore_pointers: rules.ignore_pointers.clone(),
        scrub: rules
            .scrub
            .iter()
            .map(|rule| Ok((regex(&rule.pattern)?, rule.with.clone())))
            .collect::<Result<_, String>>()?,
        alias: rules
            .alias
            .iter()
            .map(|rule| Ok((rule.name.clone(), regex(&rule.pattern)?, rule.keys.clone())))
            .collect::<Result<_, String>>()?,
        volatile_files: rules
            .volatile_files
            .iter()
            .map(|pattern| regex(pattern))
            .collect::<Result<_, String>>()?,
        optional_files: rules
            .optional_files
            .iter()
            .map(|pattern| regex(pattern))
            .collect::<Result<_, String>>()?,
        canonical_only: rules.canonical_only.clone(),
    })
}

/// Apply only the `scrub` rules of `rules`. Done before a recording is written, so text a
/// session declares as run-specific (a protected credential) never reaches the repository.
pub fn scrub(recording: &Json, rules: &Rules) -> Result<Json, String> {
    normalise(recording, &Rules { scrub: rules.scrub.clone(), ..Rules::default() })
}

/// What `ignore_headers_row_8` dropped from one recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DroppedHeaders {
    /// Headers dropped.
    pub headers: usize,
    /// Model requests that lost at least one.
    pub requests: usize,
}

fn header_matches(names: &[String], header: &str) -> bool {
    names.iter().any(|name| match name.strip_suffix('*') {
        Some(prefix) => header
            .as_bytes()
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes())),
        None => header.eq_ignore_ascii_case(name),
    })
}

/// Check `ignore_headers_row_8`'s names: non-empty, with `*` only as the last character.
fn check_header_names(names: &[String]) -> Result<(), String> {
    for name in names {
        let body = name.strip_suffix('*').unwrap_or(name);
        if body.is_empty() || body.contains('*') {
            return Err(format!(
                "bad ignore_headers_row_8 name {name:?}: a header name, optionally ending in *"
            ));
        }
    }
    Ok(())
}

/// Drop `ignore_headers_row_8`'s headers from each model request, and count them.
pub fn drop_row_8_headers(recording: &mut Json, rules: &Rules) -> Result<DroppedHeaders, String> {
    check_header_names(&rules.ignore_headers_row_8)?;
    let mut dropped = DroppedHeaders::default();
    if rules.ignore_headers_row_8.is_empty() {
        return Ok(dropped);
    }
    let Some(requests) = recording.get_mut("model_requests").and_then(Json::as_array_mut) else {
        return Ok(dropped);
    };
    for request in requests {
        let Some(headers) = request.get_mut("headers").and_then(Json::as_array_mut) else { continue };
        let before = headers.len();
        headers.retain(|header| {
            let name = header.get(0).and_then(Json::as_str).unwrap_or("");
            !header_matches(&rules.ignore_headers_row_8, name)
        });
        if headers.len() < before {
            dropped.headers += before - headers.len();
            dropped.requests += 1;
        }
    }
    Ok(dropped)
}

/// What `header_name_case_row_40` changed in one recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FoldedNames {
    /// Header names that were not already lowercase.
    pub headers: usize,
    /// Model requests holding at least one.
    pub requests: usize,
}

/// Lowercase each model request's header names when `header_name_case_row_40` is set, and
/// count the names that changed.
pub fn fold_header_names(recording: &mut Json, rules: &Rules) -> FoldedNames {
    let mut folded = FoldedNames::default();
    if !rules.header_name_case_row_next {
        return folded;
    }
    let Some(requests) = recording.get_mut("model_requests").and_then(Json::as_array_mut) else {
        return folded;
    };
    for request in requests {
        let Some(headers) = request.get_mut("headers").and_then(Json::as_array_mut) else { continue };
        let mut changed = 0;
        for header in headers {
            if let Some(name) = header.get_mut(0) {
                if let Some(text) = name.as_str() {
                    let lower = text.to_ascii_lowercase();
                    if lower != text {
                        changed += 1;
                        *name = Json::String(lower);
                    }
                }
            }
        }
        if changed > 0 {
            folded.headers += changed;
            folded.requests += 1;
        }
    }
    folded
}

/// Apply `rules` to a recording. Aliases are numbered in document order.
pub fn normalise(recording: &Json, rules: &Rules) -> Result<Json, String> {
    let compiled = compile(rules)?;
    let mut seen: HashMap<(usize, String), usize> = HashMap::new();
    let mut counts = vec![0usize; compiled.alias.len()];
    let mut recording = recording.clone();
    drop_row_8_headers(&mut recording, rules)?;
    fold_header_names(&mut recording, rules);
    // An optional file is left out, present or not. A volatile file keeps its path (it must
    // still exist) and loses everything else.
    if let Some(files) = recording.get_mut("files").and_then(Json::as_array_mut) {
        files.retain(|file| {
            !file
                .get("path")
                .and_then(Json::as_str)
                .is_some_and(|path| compiled.optional_files.iter().any(|pattern| pattern.is_match(path)))
        });
        for file in files {
            let volatile = file
                .get("path")
                .and_then(Json::as_str)
                .is_some_and(|path| compiled.volatile_files.iter().any(|pattern| pattern.is_match(path)));
            if let (true, Some(entry)) = (volatile, file.as_object_mut()) {
                entry.retain(|key, _| key == "path");
                entry.insert("volatile".into(), Json::Bool(true));
            }
        }
    }
    let mut normal = walk(&recording, "", None, &compiled, &mut seen, &mut counts);
    // Files are listed by path. A run-specific identifier in a path (a campaign's folder) can
    // reorder them between runs, so they are ordered again by the aliased path.
    if let Some(files) = normal.get_mut("files").and_then(Json::as_array_mut) {
        files.sort_by(|left, right| {
            let path = |file: &Json| file.get("path").and_then(Json::as_str).unwrap_or_default().to_owned();
            path(left).cmp(&path(right))
        });
    }
    Ok(normal)
}

fn walk(
    value: &Json,
    pointer: &str,
    key: Option<&str>,
    rules: &Compiled,
    seen: &mut HashMap<(usize, String), usize>,
    counts: &mut [usize],
) -> Json {
    match value {
        Json::String(text) => Json::String(rewrite(text, key, rules, seen, counts)),
        Json::Array(items) => Json::Array(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let child = format!("{pointer}/{index}");
                    // An exact pointer may name an array item too, such as one header's value.
                    if rules.ignore_pointers.contains(&child) {
                        return Json::String("<ignored>".into());
                    }
                    walk(item, &child, key, rules, seen, counts)
                })
                .collect(),
        ),
        Json::Object(map) => {
            let parent = key;
            let mut out = sylvia_base::JsonMap::new();
            for (key, item) in map {
                let child = format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                let scoped = parent.is_some_and(|parent| {
                    rules.ignore_keys.iter().any(|rule| rule.split_once('/') == Some((parent, key.as_str())))
                });
                if rules.ignore_keys.contains(key) || scoped || rules.ignore_pointers.contains(&child) {
                    out.insert(key.clone(), Json::String("<ignored>".into()));
                    continue;
                }
                if rules.canonical_only.contains(key) {
                    if let Json::String(format) = item {
                        let kept = if format == CANONICAL_FORMAT { CANONICAL_FORMAT } else { NOT_CANONICAL };
                        out.insert(key.clone(), Json::String(kept.into()));
                        continue;
                    }
                }
                // Identifiers are also used as object keys.
                let value = walk(item, &child, Some(key), rules, seen, counts);
                out.insert(rewrite(key, None, rules, seen, counts), value);
            }
            Json::Object(out)
        }
        other => other.clone(),
    }
}

fn rewrite(
    text: &str,
    key: Option<&str>,
    rules: &Compiled,
    seen: &mut HashMap<(usize, String), usize>,
    counts: &mut [usize],
) -> String {
    let mut text = text.to_owned();
    for (index, (name, pattern, keys)) in rules.alias.iter().enumerate() {
        let applies = keys.is_empty() || key.is_some_and(|key| keys.iter().any(|allowed| allowed == key));
        if !applies || !pattern.is_match(&text) {
            continue;
        }
        text = pattern
            .replace_all(&text, |found: &regex::Captures<'_>| {
                let number = *seen.entry((index, found[0].to_owned())).or_insert_with(|| {
                    counts[index] += 1;
                    counts[index]
                });
                format!("<{name}:{number}>")
            })
            .into_owned();
    }
    for (pattern, with) in &rules.scrub {
        if pattern.is_match(&text) {
            text = pattern.replace_all(&text, with.as_str()).into_owned();
        }
    }
    text
}

/// One place where two normalised recordings differ.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// JSON pointer into the recording.
    pub pointer: String,
    /// What the reference has there.
    pub reference: String,
    /// What the candidate has there.
    pub candidate: String,
}

/// The product version every recording reports; a re-recording keeps it ([`map_product_version`]).
pub const REFERENCE_VERSION: &str = "0.4.1";

/// Keys whose value is the running product's version.
const VERSION_KEYS: [&str; 3] = ["app_version", "build_version", "current_version"];

/// Map a candidate owner's own product version to the reference's, under the keys that carry
/// it and nowhere else: `app_version`, `build_version` and `current_version`, and `version` in an
/// object that also has `release_channel` (application info) or `build_version` (a support
/// report's application). A session's own `${owner_version}` inputs are recorded as the
/// reference's version already (`session::record`), so they need no mapping here. The same keys
/// are mapped inside JSON text (a report's content, a file the owner wrote). Returns how many values were mapped; nothing changes when the versions agree.
pub fn map_product_version(recording: &mut Json, owner: &str, reference: &str) -> Result<usize, String> {
    if owner.is_empty() || owner == reference {
        return Ok(0);
    }
    let owner_text = regex::escape(owner);
    let keyed =
        Regex::new(&format!(r#"("(?:app_version|build_version|current_version)"\s*:\s*")({owner_text})(")"#))
            .map_err(|error| error.to_string())?;
    // `regex` has no lookahead: the following `"build_version"` key is matched and kept.
    let beside = Regex::new(&format!(r#"("version"\s*:\s*")({owner_text})("\s*,\s*"build_version")"#))
        .map_err(|error| error.to_string())?;
    let mut count = 0;
    map_versions(recording, owner, reference, &keyed, &beside, &mut count);
    Ok(count)
}

fn map_versions(
    value: &mut Json,
    owner: &str,
    reference: &str,
    keyed: &Regex,
    beside: &Regex,
    count: &mut usize,
) {
    match value {
        Json::Object(map) => {
            let application = map.contains_key("release_channel") || map.contains_key("build_version");
            for (key, item) in map.iter_mut() {
                let named = VERSION_KEYS.contains(&key.as_str()) || (key == "version" && application);
                match item {
                    Json::String(text) if named && text == owner => {
                        *text = reference.to_owned();
                        *count += 1;
                    }
                    _ => map_versions(item, owner, reference, keyed, beside, count),
                }
            }
        }
        Json::Array(items) => {
            for item in items {
                map_versions(item, owner, reference, keyed, beside, count);
            }
        }
        Json::String(text) if text.contains(owner) => {
            let mut mapped = 0;
            let replaced = keyed.replace_all(text, |caps: &regex::Captures| {
                mapped += 1;
                format!("{}{reference}{}", &caps[1], &caps[3])
            });
            let replaced = beside
                .replace_all(&replaced, |caps: &regex::Captures| {
                    mapped += 1;
                    format!("{}{reference}{}", &caps[1], &caps[3])
                })
                .into_owned();
            if mapped > 0 {
                *text = replaced;
                *count += mapped;
            }
        }
        _ => {}
    }
}

/// List the differences between two normalised recordings, at most `limit`.
pub fn compare(reference: &Json, candidate: &Json, limit: usize) -> Vec<Difference> {
    let mut found = Vec::new();
    visit(reference, candidate, "", &mut found, limit);
    found
}

fn brief(value: &Json) -> String {
    let text = value.to_string();
    if text.chars().count() > 200 {
        let head: String = text.chars().take(200).collect();
        format!("{head}... ({} bytes)", text.len())
    } else {
        text
    }
}

fn visit(reference: &Json, candidate: &Json, pointer: &str, found: &mut Vec<Difference>, limit: usize) {
    if found.len() >= limit {
        return;
    }
    let mut note = |reference: String, candidate: String| {
        found.push(Difference {
            pointer: if pointer.is_empty() { "/".into() } else { pointer.to_owned() },
            reference,
            candidate,
        });
    };
    match (reference, candidate) {
        (Json::Object(left), Json::Object(right)) => {
            // Key order is behaviour: clients read it and it reaches hashed bytes.
            let left_keys: Vec<&String> = left.keys().collect();
            let right_keys: Vec<&String> = right.keys().collect();
            if left_keys != right_keys {
                let mut sorted_left = left_keys.clone();
                let mut sorted_right = right_keys.clone();
                sorted_left.sort();
                sorted_right.sort();
                if sorted_left == sorted_right {
                    note(format!("key order {left_keys:?}"), format!("key order {right_keys:?}"));
                } else {
                    let missing: Vec<_> = left_keys.iter().filter(|key| !right.contains_key(**key)).collect();
                    let extra: Vec<_> = right_keys.iter().filter(|key| !left.contains_key(**key)).collect();
                    // A recorded frontend file on one side only: the hosts served different files.
                    let frontend = missing.iter().chain(&extra).any(|key| key.as_str() == "frontend_file");
                    let why = if frontend {
                        " (the two hosts served different frontend files: each must serve this \
                         checkout's src-tauri/frontend)"
                    } else {
                        ""
                    };
                    note(format!("has keys {missing:?}{why}"), format!("has keys {extra:?}"));
                }
            }
            for (key, left_value) in left {
                if let Some(right_value) = right.get(key) {
                    let child = format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                    visit(left_value, right_value, &child, found, limit);
                }
            }
        }
        (Json::Array(left), Json::Array(right)) => {
            if left.len() != right.len() {
                note(format!("{} items", left.len()), format!("{} items", right.len()));
            }
            for (index, (left_value, right_value)) in left.iter().zip(right).enumerate() {
                visit(left_value, right_value, &format!("{pointer}/{index}"), found, limit);
            }
        }
        // Integers and floats are distinct in the encodings Sylvia hashes.
        (Json::Number(left), Json::Number(right)) => {
            if left.to_string() != right.to_string() {
                note(left.to_string(), right.to_string());
            }
        }
        (left, right) => {
            if left != right {
                note(brief(left), brief(right));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_owner_version_maps_only_under_its_keys() {
        let report = "{\"application\": {\n    \"version\": \"0.4.2\",\n    \"build_version\": \"0.4.2\"}, \"version\": \"0.4.2\"}";
        let mut recording = json!({
            "lines": [{"app_version": "0.4.2", "build_version": "0.4.2", "package_version": "0.4.2"}],
            "info": {"version": "0.4.2", "release_channel": "alpha"},
            "ruleset": {"version": "0.4.2", "name": "x"},
            "update": {"current_version": "0.4.2", "version": "0.4.3"},
            "release": {"version": "0.4.2", "target": "windows-x86_64"},
            "content": report,
            "file": "{\"current_version\":\"0.4.2\",\"version\":\"0.4.2\"}",
        });
        assert_eq!(map_product_version(&mut recording, "0.4.2", "0.4.1").unwrap(), 7);
        let mapped = "{\"application\": {\n    \"version\": \"0.4.1\",\n    \"build_version\": \"0.4.1\"}, \"version\": \"0.4.2\"}";
        assert_eq!(
            recording,
            json!({
                "lines": [{"app_version": "0.4.1", "build_version": "0.4.1", "package_version": "0.4.2"}],
                "info": {"version": "0.4.1", "release_channel": "alpha"},
                "ruleset": {"version": "0.4.2", "name": "x"},
                "update": {"current_version": "0.4.1", "version": "0.4.3"},
                "release": {"version": "0.4.2", "target": "windows-x86_64"},
                "content": mapped,
                "file": "{\"current_version\":\"0.4.1\",\"version\":\"0.4.2\"}",
            })
        );
        let mut same = json!({"app_version": "0.4.1"});
        assert_eq!(map_product_version(&mut same, "0.4.1", "0.4.1").unwrap(), 0);
    }

    #[test]
    fn aliases_number_identifiers_by_first_appearance() {
        let rules = Rules {
            alias: vec![Alias {
                name: "campaign".into(),
                pattern: "campaign-[0-9a-f]{8}".into(),
                keys: Vec::new(),
            }],
            ..Rules::default()
        };
        let first = json!({"a": "campaign-aaaaaaaa", "b": ["campaign-bbbbbbbb", "campaign-aaaaaaaa"]});
        let second = json!({"a": "campaign-11111111", "b": ["campaign-22222222", "campaign-11111111"]});
        let swapped = json!({"a": "campaign-11111111", "b": ["campaign-22222222", "campaign-22222222"]});
        let normal = |value| normalise(value, &rules).unwrap();
        assert!(compare(&normal(&first), &normal(&second), 10).is_empty());
        assert_eq!(compare(&normal(&first), &normal(&swapped), 10).len(), 1);
    }

    #[test]
    fn files_are_ordered_by_their_aliased_path() {
        let rules = Rules {
            alias: vec![Alias {
                name: "campaign".into(),
                pattern: "campaign-[0-9a-f]{8}".into(),
                keys: vec!["campaign_id".into(), "path".into()],
            }],
            ..Rules::default()
        };
        // The same two campaigns, created in the same order, listed in path order.
        let first = json!({
            "steps": [{"campaign_id": "campaign-bbbbbbbb"}, {"campaign_id": "campaign-aaaaaaaa"}],
            "files": [{"path": "campaigns/campaign-aaaaaaaa/plan", "bytes": 2},
                      {"path": "campaigns/campaign-bbbbbbbb/plan", "bytes": 1}]
        });
        let second = json!({
            "steps": [{"campaign_id": "campaign-11111111"}, {"campaign_id": "campaign-22222222"}],
            "files": [{"path": "campaigns/campaign-11111111/plan", "bytes": 1},
                      {"path": "campaigns/campaign-22222222/plan", "bytes": 2}]
        });
        let normal = |value| normalise(value, &rules).unwrap();
        assert!(compare(&normal(&first), &normal(&second), 10).is_empty());
        let mut wrong = second.clone();
        wrong["files"][0]["bytes"] = json!(3);
        assert_eq!(compare(&normal(&first), &normal(&wrong), 10).len(), 1);
    }

    #[test]
    fn optional_files_are_left_out_whether_present_or_not() {
        let rules = Rules {
            volatile_files: vec!["^diagnostics/".into()],
            optional_files: vec![r"^diagnostics/runtime\.pending\.jsonl$".into()],
            ..Rules::default()
        };
        let without =
            json!({"files": [{"path": "diagnostics/runtime.jsonl", "bytes": 1}, {"path": "z", "bytes": 1}]});
        let with = json!({"files": [{"path": "diagnostics/runtime.jsonl", "bytes": 9},
                                    {"path": "diagnostics/runtime.pending.jsonl", "bytes": 4},
                                    {"path": "z", "bytes": 1}]});
        let normal = |value| normalise(value, &rules).unwrap();
        assert!(compare(&normal(&without), &normal(&with), 10).is_empty());
        // A volatile file must still exist, and any other file still counts.
        let missing = json!({"files": [{"path": "z", "bytes": 1}]});
        assert!(!compare(&normal(&without), &normal(&missing), 10).is_empty());
    }

    #[test]
    fn a_left_over_diagnostics_replacement_is_optional_in_every_session() {
        // A session that declares only its diagnostics folder volatile, as most do.
        let session = Rules { volatile_files: vec!["^diagnostics/".into()], ..Rules::default() };
        let rules = Rules::defaults().merged(session);
        let reference = json!({"files": [{"path": "diagnostics/runtime.jsonl", "bytes": 1}]});
        let left_over = json!({"files": [{"path": "diagnostics/runtime.jsonl", "bytes": 9},
                                         {"path": "diagnostics/runtime.pending.jsonl", "bytes": 4}]});
        let normal = |value| normalise(value, &rules).unwrap();
        assert!(compare(&normal(&reference), &normal(&left_over), 10).is_empty());
        assert!(compare(&normal(&left_over), &normal(&reference), 10).is_empty());
        // Any other extra file in the diagnostics folder still counts.
        let extra = json!({"files": [{"path": "diagnostics/runtime.jsonl", "bytes": 1},
                                     {"path": "diagnostics/other.jsonl", "bytes": 4}]});
        assert!(!compare(&normal(&reference), &normal(&extra), 10).is_empty());
    }

    #[test]
    fn times_and_durations_are_allowed_but_values_are_not() {
        let rules = Rules::defaults();
        let first = json!({"at": "2026-11-21T03:04:05.123456+00:00", "duration_ms": 12.5, "hp": 7});
        let second = json!({"at": "2026-11-22T09:00:00Z", "duration_ms": 80.1, "hp": 7});
        let third = json!({"at": "2026-11-22T09:00:00Z", "duration_ms": 80.1, "hp": 7.0});
        let normal = |value| normalise(value, &rules).unwrap();
        assert!(compare(&normal(&first), &normal(&second), 10).is_empty());
        let differences = compare(&normal(&first), &normal(&third), 10);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].pointer, "/hp");
    }

    #[test]
    fn journal_identities_are_fresh_but_the_chain_verdict_is_not() {
        let rules = Rules::defaults();
        let normal = |value: Json| normalise(&value, &rules).unwrap();
        let run = |id: &str, inference: &str, head: &str, broken: Json| {
            json!({
                "journal_chain": {"records": 1, "broken": broken},
                "row": {"message_id": format!("wire-journal-{id}"), "content_json": {"$json": {
                    "journal_record_id": id, "head": head, "previous_head": head,
                    "entries": [{"m": {"_native_reference": {"response_id": format!("inference-{inference}")}}}],
                }}},
            })
        };
        let first = run(&"a".repeat(32), &"b".repeat(32), "1", json!([]));
        let second = run(&"c".repeat(32), &"d".repeat(32), "2", json!([]));
        assert!(compare(&normal(first.clone()), &normal(second), 10).is_empty());
        let broken = run(&"c".repeat(32), &"d".repeat(32), "2", json!([{"sequence": 4, "problem": "p"}]));
        let differences = compare(&normal(first), &normal(broken), 10);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].pointer, "/journal_chain/broken");
    }

    #[test]
    fn keyed_aliases_leave_other_values_alone() {
        let rules = Rules::defaults();
        let hex = "0123456789abcdef0123456789abcdef";
        let other = "fedcba9876543210fedcba9876543210";
        let normal = |value: Json| normalise(&value, &rules).unwrap();
        // Under `id` the spelling is free; under `content_hash` it is not.
        assert!(compare(&normal(json!({"id": hex})), &normal(json!({"id": other})), 10).is_empty());
        assert_eq!(
            compare(&normal(json!({"content_hash": hex})), &normal(json!({"content_hash": other})), 10).len(),
            1
        );
    }

    #[test]
    fn diagnostic_ids_may_group_differently_across_a_minute() {
        // Two identical refusals share one record within a minute and split across one, so one
        // run may give both replies the same `diagnostic_id` and the other two. Only presence counts.
        let rules = Rules::defaults();
        let hex = "0123456789abcdef0123456789abcdef";
        let other = "fedcba9876543210fedcba9876543210";
        let normal = |value: Json| normalise(&value, &rules).unwrap();
        let replies = |first: &str, second: &str| json!([{"error": {"diagnostic_id": first}}, {"error": {"diagnostic_id": second}}]);
        assert!(compare(&normal(replies(hex, hex)), &normal(replies(hex, other)), 10).is_empty());
        let missing = json!([{"error": {"diagnostic_id": hex}}, {"error": {}}]);
        assert_eq!(compare(&normal(replies(hex, hex)), &normal(missing), 10).len(), 1);
    }

    #[test]
    fn row_8_headers_are_dropped_by_exact_name_or_prefix_and_counted() {
        let request = |headers: Json| json!({"method": "POST", "headers": headers});
        let mut recording = json!({"model_requests": [
            request(json!([["Host", "h"], ["user-agent", "python-httpx/0.28.1"], ["Accept-Encoding", "gzip"],
                           ["X-Stainless-Lang", "python"], ["x-stainless-retry-count", "0"], ["Content-Type", "application/json"]])),
            request(json!([["Host", "h"], ["User-Agent", "SylviaGM/0.4.1"]])),
            request(json!([["Host", "h"], ["X-Stainless", "no dash: not the prefix"], ["Connectionless", "kept"]])),
        ]});
        let rules = Rules {
            ignore_headers_row_8: vec![
                "User-Agent".into(),
                "Accept-Encoding".into(),
                "Connection".into(),
                "X-Stainless-*".into(),
            ],
            ..Rules::default()
        };
        let dropped = drop_row_8_headers(&mut recording, &rules).unwrap();
        assert_eq!(dropped, DroppedHeaders { headers: 5, requests: 2 });
        assert_eq!(
            recording["model_requests"][0]["headers"],
            json!([["Host", "h"], ["Content-Type", "application/json"]])
        );
        assert_eq!(recording["model_requests"][1]["headers"], json!([["Host", "h"]]));
        // Exact names are whole names, and a prefix ends where its * is.
        assert_eq!(recording["model_requests"][2]["headers"].as_array().unwrap().len(), 3);
        // Every other header is still compared: a changed one still differs.
        let mut other = recording.clone();
        other["model_requests"][0]["headers"][1][1] = json!("text/plain");
        assert_eq!(
            compare(&normalise(&recording, &rules).unwrap(), &normalise(&other, &rules).unwrap(), 10).len(),
            1
        );
    }

    #[test]
    fn header_name_case_folds_names_only() {
        let recording = json!({"model_requests": [
            {"method": "GET", "headers": [["Host", "h"], ["Accept", "*/*"], ["Authorization", null]]},
            {"method": "GET", "headers": [["host", "h"]]},
        ]});
        let lower = json!({"model_requests": [
            {"method": "GET", "headers": [["host", "h"], ["accept", "*/*"], ["authorization", null]]},
            {"method": "GET", "headers": [["host", "h"]]},
        ]});
        let off = Rules::default();
        assert_eq!(
            compare(&normalise(&recording, &off).unwrap(), &normalise(&lower, &off).unwrap(), 10).len(),
            3
        );
        let on = Rules { header_name_case_row_next: true, ..Rules::default() };
        assert_eq!(fold_header_names(&mut recording.clone(), &on), FoldedNames { headers: 3, requests: 1 });
        assert!(
            compare(&normalise(&recording, &on).unwrap(), &normalise(&lower, &on).unwrap(), 10).is_empty()
        );
        // Values and order still count.
        let mut value = lower.clone();
        value["model_requests"][0]["headers"][1][1] = json!("application/json");
        assert_eq!(
            compare(&normalise(&recording, &on).unwrap(), &normalise(&value, &on).unwrap(), 10).len(),
            1
        );
        let mut order = lower.clone();
        order["model_requests"][0]["headers"].as_array_mut().unwrap().swap(0, 1);
        assert!(
            !compare(&normalise(&recording, &on).unwrap(), &normalise(&order, &on).unwrap(), 10).is_empty()
        );
        // The session key is the row's name.
        let parsed: Rules = serde_json::from_value(json!({"header_name_case_row_40": true})).unwrap();
        assert!(parsed.header_name_case_row_next);
    }

    #[test]
    fn row_8_header_names_must_be_names() {
        for bad in ["", "*", "X-*-Lang", "**"] {
            let rules = Rules { ignore_headers_row_8: vec![bad.into()], ..Rules::default() };
            assert!(drop_row_8_headers(&mut json!({}), &rules).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn volatile_files_must_exist_but_may_differ() {
        let rules = Rules { volatile_files: vec!["^diagnostics/".into()], ..Rules::default() };
        let first = json!({"files": [{"path": "diagnostics/runtime.jsonl", "bytes": 10}, {"path": "a.md", "bytes": 3}]});
        let second = json!({"files": [{"path": "diagnostics/runtime.jsonl", "bytes": 99}, {"path": "a.md", "bytes": 3}]});
        let third = json!({"files": [{"path": "a.md", "bytes": 3}]});
        let normal = |value| normalise(value, &rules).unwrap();
        assert!(compare(&normal(&first), &normal(&second), 10).is_empty());
        assert!(!compare(&normal(&first), &normal(&third), 10).is_empty());
    }

    #[test]
    fn only_the_stand_in_host_port_may_differ_in_headers() {
        let rules = Rules::defaults();
        let normal = |value: Json| normalise(&value, &rules).unwrap();
        let first = json!({"headers": [["Host", "127.0.0.1:51296"], ["Content-Length", "37814"]]});
        let second = json!({"headers": [["Host", "127.0.0.1:63279"], ["Content-Length", "37814"]]});
        let longer = json!({"headers": [["Host", "127.0.0.1:63279"], ["Content-Length", "37815"]]});
        assert!(compare(&normal(first.clone()), &normal(second), 10).is_empty());
        assert_eq!(compare(&normal(first), &normal(longer), 10).len(), 1);
    }

    #[test]
    fn a_scoped_key_is_ignored_only_under_its_parent() {
        let rules = Rules { ignore_keys: vec!["activity_timing/revision".into()], ..Rules::default() };
        let normal = |value: Json| normalise(&value, &rules).unwrap();
        let first = json!({"revision": 4, "content": {"activity_timing": {"phase": "working", "revision": 4}},
                           "rows": [{"$json": {"activity_timing": {"revision": 4}}}]});
        let second = json!({"revision": 4, "content": {"activity_timing": {"phase": "working", "revision": 3}},
                            "rows": [{"$json": {"activity_timing": {"revision": 3}}}]});
        assert!(compare(&normal(first.clone()), &normal(second), 10).is_empty());
        // A campaign revision elsewhere is still compared, and so is a missing key.
        let other = json!({"revision": 5, "content": {"activity_timing": {"phase": "working", "revision": 4}},
                           "rows": [{"$json": {"activity_timing": {"revision": 4}}}]});
        let differences = compare(&normal(first.clone()), &normal(other), 10);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].pointer, "/revision");
        let missing = json!({"revision": 4, "content": {"activity_timing": {"phase": "working"}},
                             "rows": [{"$json": {"activity_timing": {"revision": 4}}}]});
        assert_eq!(compare(&normal(first), &normal(missing), 10).len(), 1);
        // Nested deeper than directly inside `activity_timing`, it is compared.
        let deep = |value: u64| json!({"activity_timing": {"inner": {"revision": value}}});
        assert_eq!(compare(&normal(deep(1)), &normal(deep(2)), 10).len(), 1);
    }

    #[test]
    fn an_ignored_pointer_may_name_an_array_item() {
        let rules = Rules { ignore_pointers: vec!["/requests/0/headers/1/1".into()], ..Rules::default() };
        let normal = |length: &str, other: &str| {
            normalise(
                &json!({"requests": [{"headers": [["Host", other], ["Content-Length", length]]}]}),
                &rules,
            )
            .unwrap()
        };
        assert!(compare(&normal("193457", "a"), &normal("193463", "a"), 10).is_empty());
        // The other header in the same array is still compared.
        let differences = compare(&normal("1", "a"), &normal("1", "b"), 10);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].pointer, "/requests/0/headers/0/1");
    }

    #[test]
    fn only_canonical_or_not_is_compared_of_a_texts_formatting() {
        let rules = Rules::defaults();
        let normal = |value: Json| normalise(&value, &rules).unwrap();
        let request = |format: &str, hp: i64| json!({"model_requests": [{"body": {"hp": hp}, "body_encoding": format}]});
        let stored = |format: &str, hp: Json| json!({"database": {"tables": {"t": {"rows": [{"payload": {"$encoding": format, "$json": {"hp": hp}}}]}}}});
        // A model request's body formatting is not compared at all; its parsed body is.
        assert!(compare(&normal(request("wire", 7)), &normal(request("default", 7)), 10).is_empty());
        assert!(compare(&normal(request("compact_unicode", 7)), &normal(request("other", 7)), 10).is_empty());
        let changed = compare(&normal(request("wire", 7)), &normal(request("wire", 8)), 10);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].pointer, "/model_requests/0/body/hp");
        // The body formatting key must still be there.
        let missing = json!({"model_requests": [{"body": {"hp": 7}}]});
        assert_eq!(compare(&normal(request("wire", 7)), &normal(missing), 10).len(), 1);

        // A stored value's formatting: any non-canonical name may change into another...
        assert!(
            compare(&normal(stored("wire", json!(7))), &normal(stored("default", json!(7))), 10).is_empty()
        );
        assert!(
            compare(&normal(stored("indent2", json!(7))), &normal(stored("other", json!(7))), 10).is_empty()
        );
        // ...but canonical (hashed) text must stay canonical, either way round.
        let pointer = "/database/tables/t/rows/0/payload/$encoding";
        for (left, right) in [("canonical", "wire"), ("default", "canonical"), ("canonical", "other")] {
            let found = compare(&normal(stored(left, json!(7))), &normal(stored(right, json!(7))), 10);
            assert_eq!(found.len(), 1, "{left} against {right}");
            assert_eq!(found[0].pointer, pointer);
        }
        // The parsed value is still compared exactly, integer and float apart.
        for other in [json!(8), json!(7.0), json!("7")] {
            let found =
                compare(&normal(stored("canonical", json!(7))), &normal(stored("canonical", other)), 10);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].pointer, "/database/tables/t/rows/0/payload/$json/hp");
        }
        let found = compare(&normal(stored("wire", json!(7))), &normal(stored("default", json!(8))), 10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pointer, "/database/tables/t/rows/0/payload/$json/hp");
    }

    #[test]
    fn canonical_only_keys_add_up_and_leave_other_keys_alone() {
        let rules =
            Rules::default().merged(Rules { canonical_only: vec!["format".into()], ..Rules::default() });
        let normal = |value: Json| normalise(&value, &rules).unwrap();
        assert!(
            compare(&normal(json!({"format": "wire"})), &normal(json!({"format": "default"})), 10).is_empty()
        );
        assert_eq!(
            compare(&normal(json!({"style": "wire"})), &normal(json!({"style": "default"})), 10).len(),
            1
        );
        // Without the defaults, `$encoding` is compared exactly.
        assert_eq!(
            compare(&normal(json!({"$encoding": "wire"})), &normal(json!({"$encoding": "default"})), 10)
                .len(),
            1
        );
        let parsed: Rules = serde_json::from_value(json!({"canonical_only": ["format"]})).unwrap();
        assert_eq!(parsed.canonical_only, vec!["format".to_owned()]);
    }

    #[test]
    fn key_order_is_a_difference() {
        let differences = compare(&json!({"a": 1, "b": 2}), &json!({"b": 2, "a": 1}), 10);
        assert_eq!(differences.len(), 1);
        assert!(differences[0].reference.starts_with("key order"));
    }

    #[test]
    fn a_frontend_file_on_one_side_says_the_hosts_served_different_files() {
        let recorded = json!({"status": 200, "frontend_file": "app.js"});
        let whole = json!({"status": 200, "bytes": 3, "sha256": "abc"});
        for (reference, candidate) in [(&recorded, &whole), (&whole, &recorded)] {
            let differences = compare(reference, candidate, 10);
            assert_eq!(differences.len(), 1);
            assert!(
                differences[0].reference.ends_with("(the two hosts served different frontend files: each must serve this checkout's src-tauri/frontend)"),
                "{}",
                differences[0].reference
            );
        }
        let other = compare(&json!({"a": 1}), &json!({"b": 1}), 10);
        assert_eq!(other[0].reference, r#"has keys ["a"]"#);
    }
}
