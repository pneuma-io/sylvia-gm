//! `cargo xtask ratchet`: counts that may only fall, and the harness-limit register.
//!
//! The counts in `xtask/ratchet.txt` are patterns the agent rules forbid but the code still has
//! many of (AGENTS.md, "Rules and what enforces them"). A count above its recorded value fails;
//! a lower one passes, and `--update` records it so it can't rise back. Raising a count is a
//! hand edit to `ratchet.txt` that a reviewer sees.
//!
//! The harness-limit register: every size, count or time limit declared as a constant in the
//! provider, agent and owner crates or the page scripts must be named in
//! `docs/architecture/harness-limits.md`, which says why it exists and which leading harness
//! does the same.
//!
//! Row ids: each row of `docs/rust-port/differences.md` and the port's ledger
//! (`docs/rust-port/ledger/port-differences.md`) has an id no other row in that document uses.
//!
//! Test code is left out of the code counts: `tests/` folders, `tests.rs` files, and everything
//! after a `#[cfg(test)]` that opens an inline module. The ruleset-name count takes tests too: no
//! code and no test names a campaign or a ruleset's content (xtask/src/ruleset_names.rs). Its data
//! file's entries are counted by package, and a second data file of that kind fails.
//!
//! `ruleset-check` is computed, not scanned: the ruleset check's findings in the bundled rulesets,
//! by `<package>:<rule>` (xtask/src/ruleset.rs).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use regex::Regex;

use crate::ruleset_names::{self, Names};
use crate::util::{files_under, Context, Result};

const RATCHET: &str = "xtask/ratchet.txt";
const REGISTER: &str = "docs/architecture/harness-limits.md";
const FRONTEND: &str = "src-tauri/frontend";
const HARNESS_CRATES: [&str; 3] = ["crates/sylvia-provider", "crates/sylvia-agent", "crates/sylvia-owner"];
const DIFFERENCE_DOCUMENTS: [&str; 2] =
    ["docs/rust-port/differences.md", "docs/rust-port/ledger/port-differences.md"];

/// What each count measures, in the order `ratchet.txt` lists them.
const MEASURES: [(&str, &str); 8] = [
    ("python-comments", "comment lines naming Python or its libraries"),
    ("history-comments", "comment lines citing issues, port rows, lanes or what code used to do"),
    ("name-only-docs", "doc comments that only repeat a name"),
    ("json-maps", "untyped JSON maps (JsonMap, Json::Object, serde_json::Map) outside tests"),
    ("error-class-names", "Python exception class names given to errors (with_error_type) outside tests"),
    (
        "ruleset-names",
        "code and test lines naming a campaign or a ruleset's content (xtask/src/ruleset_names.rs)",
    ),
    ("undeclared-roles", "entries in rulesets/undeclared-roles.json, by package"),
    (
        "ruleset-check",
        "ruleset check findings per bundled package and rule (`cargo xtask ruleset check --counts`)",
    ),
];

/// The measures computed from something other than source lines.
const COMPUTED: [&str; 2] = ["undeclared-roles", "ruleset-check"];

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let outcome = match arguments {
        [] => check(root, false),
        [flag] if flag == "--update" => check(root, true),
        [flag, measure, area] if flag == "--show" => show(root, measure, area),
        _ => {
            eprintln!("usage: cargo xtask ratchet [--update | --show MEASURE AREA]");
            return 2;
        }
    };
    match outcome {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            eprintln!("ratchet: {error}");
            1
        }
    }
}

struct Patterns {
    python: Regex,
    history: Regex,
    name_only: Regex,
    json_map: Regex,
    error_class: Regex,
    rust_limit: Regex,
    script_limit: Regex,
}

impl Patterns {
    fn new() -> Self {
        let compile = |pattern: &str| Regex::new(pattern).expect("a valid pattern");
        Self {
            python: compile(r"(?i)\bc?python\b|\.py\b|\bhttpx\b|\bpydantic\b|\burllib\b|`_[a-z][a-z0-9_]*"),
            history: compile(
                r"#[0-9]{2,4}\b|\b[Rr]ows? [0-9]+|\b[Ll]ane [0-9]|\bused to\b|\bpreviously\b|\bno longer\b",
            ),
            name_only: compile(r"^\s*//[/!]\s*`[^`]+`[.:]?\s*$"),
            json_map: compile(r"\bJsonMap\b|Json::Object\b|serde_json::Map\b"),
            error_class: compile(r"\bwith_error_type\("),
            rust_limit: compile(
                r"^\s*(?:pub(?:\([a-z]+\))?\s+)?const\s+([A-Z][A-Z0-9_]*)\s*:\s*(?:usize|u64|u32|u16|i64|i32|f64|Duration|TimeoutConfig)\b",
            ),
            script_limit: compile(r"^\s*const\s+([A-Z][A-Z0-9_]*)\s*=\s*[0-9]"),
        }
    }

    /// Whether a constant's name says it bounds something. Page scripts leave out `MINIMUM`,
    /// which there names layout sizes.
    fn limit_name(name: &str, script: bool) -> bool {
        let parts: &[&str] = &[
            "LIMIT",
            "MAX",
            "TIMEOUT",
            "RETR",
            "DEADLINE",
            "CEILING",
            "BUDGET",
            "IDENTICAL",
            "CONTINUATION",
            "ATTEMPT",
            "SILENCE",
        ];
        parts.iter().any(|part| name.contains(part)) || (!script && name.contains("MINIMUM"))
    }
}

/// One source line with what the counts need to know about it.
struct Line<'a> {
    file: &'a str,
    number: usize,
    text: &'a str,
    comment: bool,
    test: bool,
}

/// The areas the counts are kept for: each crate, xtask, the desktop host, the page scripts and
/// the browser and frontend tests.
fn areas(root: &Path) -> Result<Vec<String>> {
    let mut areas: Vec<String> = fs::read_dir(root.join("crates"))
        .context("crates")?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| format!("crates/{}", entry.file_name().to_string_lossy()))
        .collect();
    areas.sort();
    areas.extend(["xtask".into(), "src-tauri/src".into(), FRONTEND.into(), "tests".into()]);
    Ok(areas)
}

/// The source files of one area, as paths relative to the checkout.
fn sources(root: &Path, area: &str) -> Result<Vec<String>> {
    let base = root.join(area);
    if !base.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for relative in files_under(&base)? {
        if relative.split('/').any(|part| part == "node_modules" || part == "target") {
            continue;
        }
        let script = area == FRONTEND || area == "tests";
        let wanted = if script {
            relative.ends_with(".js") || relative.ends_with(".cjs") || relative.ends_with(".mjs")
        } else {
            relative.ends_with(".rs")
        };
        if wanted && (area != FRONTEND || !relative.contains('/')) {
            files.push(format!("{area}/{relative}"));
        }
    }
    Ok(files)
}

/// Splits a file into lines, marking comments and test code.
fn lines<'a>(file: &'a str, text: &'a str) -> Vec<Line<'a>> {
    let rust = file.ends_with(".rs");
    let test_file = rust && (file.contains("/tests/") || file.ends_with("/tests.rs"));
    let all: Vec<&str> = text.lines().collect();
    let mut out = Vec::with_capacity(all.len());
    let mut in_test = test_file;
    let mut in_block = false;
    for (index, raw) in all.iter().enumerate() {
        let trimmed = raw.trim_start();
        if rust && trimmed.starts_with("#[cfg(test)]") {
            let next = all[index + 1..].iter().map(|line| line.trim()).find(|line| !line.is_empty());
            if !next.is_some_and(|line| line.ends_with(';')) {
                in_test = true;
            }
        }
        let comment = if in_block {
            in_block = !trimmed.contains("*/");
            true
        } else if trimmed.starts_with("//") {
            true
        } else if !rust && trimmed.starts_with("/*") {
            in_block = !trimmed.contains("*/");
            true
        } else {
            false
        };
        out.push(Line { file, number: index + 1, text: raw, comment, test: in_test });
    }
    out
}

/// The lines (or files) each measure matches in one area.
fn matches(
    root: &Path,
    area: &str,
    patterns: &Patterns,
    names: &Names,
) -> Result<BTreeMap<&'static str, Vec<String>>> {
    let mut found: BTreeMap<&'static str, Vec<String>> = MEASURES
        .iter()
        .filter(|(name, _)| !COMPUTED.contains(name))
        .map(|(name, _)| (*name, Vec::new()))
        .collect();
    for file in sources(root, area)? {
        let text = fs::read_to_string(root.join(&file)).context(&file)?;
        for line in lines(&file, &text) {
            let place = || format!("{}:{}: {}", line.file, line.number, line.text.trim());
            let mut hit = |measure: &'static str, count: usize| {
                for _ in 0..count {
                    found.get_mut(measure).expect("a measure").push(place());
                }
            };
            if line.comment {
                if patterns.python.is_match(line.text) {
                    hit("python-comments", 1);
                }
                if patterns.history.is_match(line.text) {
                    hit("history-comments", 1);
                }
                if patterns.name_only.is_match(line.text) {
                    hit("name-only-docs", 1);
                }
                continue;
            }
            if names.names_any(line.text) {
                hit("ruleset-names", 1);
            }
            if !line.file.ends_with(".rs") {
                continue;
            }
            if !line.test {
                hit("json-maps", patterns.json_map.find_iter(line.text).count());
                hit("error-class-names", patterns.error_class.find_iter(line.text).count());
            }
        }
    }
    Ok(found)
}

/// `ratchet.txt`: `<measure> <area> <count>` lines; `#` starts a comment.
fn read_ratchet(path: &Path) -> Result<BTreeMap<(String, String), usize>> {
    let text = fs::read_to_string(path).context(path.display())?;
    let mut counts = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [measure, area, count] = parts[..] else {
            crate::fail!("{}:{}: expected `<measure> <area> <count>`", path.display(), index + 1);
        };
        let count = count.parse().context(format!("{}:{}", path.display(), index + 1))?;
        counts.insert((measure.to_owned(), area.to_owned()), count);
    }
    Ok(counts)
}

fn write_ratchet(path: &Path, counts: &BTreeMap<(String, String), usize>, areas: &[String]) -> Result<()> {
    let mut text = String::from(
        "# Counts that may only fall (`cargo xtask ratchet`, xtask/src/ratchet.rs). A count above its\n\
         # value here fails; `cargo xtask ratchet --update` records lower ones. Raise one only by hand,\n\
         # and say why in the pull request.\n",
    );
    for (measure, meaning) in MEASURES {
        text.push_str(&format!("\n# {measure}: {meaning}\n"));
        for area in areas {
            if let Some(count) = counts.get(&(measure.to_owned(), area.clone())) {
                text.push_str(&format!("{measure} {area} {count}\n"));
            }
        }
        // Rows kept by something other than a code area (a package, for undeclared-roles).
        for ((named, area), count) in counts {
            if named == measure && !areas.contains(area) {
                text.push_str(&format!("{measure} {area} {count}\n"));
            }
        }
    }
    fs::write(path, text).context(path.display())
}

fn check(root: &Path, update: bool) -> Result<bool> {
    let patterns = Patterns::new();
    let areas = areas(root)?;
    let path = root.join(RATCHET);
    let recorded = if path.is_file() { read_ratchet(&path)? } else { BTreeMap::new() };
    let mut next = BTreeMap::new();
    let mut passed = true;
    let names = ruleset_names::names(root)?;
    let mut counted: Vec<(&'static str, String, usize)> = Vec::new();
    for area in &areas {
        for (measure, found) in matches(root, area, &patterns, &names)? {
            counted.push((measure, area.clone(), found.len()));
        }
    }
    for (package, count) in &names.entries {
        counted.push(("undeclared-roles", package.clone(), *count));
    }
    for (key, count) in crate::ruleset::bundled_counts(root)? {
        counted.push(("ruleset-check", key, count));
    }
    for problem in ruleset_names::check_ratchet_problems(root)? {
        passed = false;
        println!("{problem}");
    }
    for second in ruleset_names::second_data_files(root)? {
        passed = false;
        println!(
            "{second}: a second file of undeclared roles; {} is the one place for them",
            ruleset_names::DATA_FILE
        );
    }
    for (measure, area, count) in counted {
        {
            let area = &area;
            let key = (measure.to_owned(), area.clone());
            match recorded.get(&key) {
                Some(&limit) if count > limit => {
                    passed = false;
                    println!(
                        "{area}: {measure} rose from {limit} to {count} ({}). \
                         `cargo xtask ratchet --show {measure} {area}` lists them.",
                        meaning(measure)
                    );
                    next.insert(key, limit);
                }
                Some(&limit) => {
                    if count < limit && !update {
                        println!("{area}: {measure} fell from {limit} to {count}; `cargo xtask ratchet --update` records it.");
                    }
                    next.insert(key, count);
                }
                None if count == 0 => {}
                None if update => {
                    next.insert(key, count);
                }
                None => {
                    passed = false;
                    println!("{area}: {measure} has {count} and no entry in {RATCHET}; `cargo xtask ratchet --update` adds it.");
                }
            }
        }
    }
    if update {
        write_ratchet(&path, &next, &areas)?;
    }
    passed &= check_register(root, &patterns)?;
    passed &= check_row_ids(root)?;
    if passed {
        println!(
            "ratchet: no count rose, every harness limit is in {REGISTER}, and no difference row id repeats"
        );
    }
    Ok(passed)
}

/// A table row's id is its first cell: `D12` in `differences.md`; `12`, `U3` or `VPR10` in the
/// port's ledger. Each must appear once, so a row cited elsewhere means one thing.
fn check_row_ids(root: &Path) -> Result<bool> {
    let mut passed = true;
    for document in DIFFERENCE_DOCUMENTS {
        let text = fs::read_to_string(root.join(document)).context(document)?;
        for (id, lines) in repeated_row_ids(&text) {
            passed = false;
            let lines = lines.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
            println!(
                "{document}: row id {id} is used on lines {lines}; take the next free number from the \
                 row-number list before writing it into a PR"
            );
        }
    }
    Ok(passed)
}

/// Each row id used more than once, with the lines it is on.
fn repeated_row_ids(text: &str) -> BTreeMap<String, Vec<usize>> {
    let row = Regex::new(r"^\|\s*([A-Z]*[0-9]+)\s*\|").expect("row id pattern");
    let mut seen: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if let Some(captures) = row.captures(line) {
            seen.entry(captures[1].to_owned()).or_default().push(index + 1);
        }
    }
    seen.retain(|_, lines| lines.len() > 1);
    seen
}

fn meaning(measure: &str) -> &'static str {
    MEASURES.iter().find(|(name, _)| *name == measure).map_or("", |(_, meaning)| meaning)
}

/// Every harness limit constant must be named, in backticks, in the register.
fn check_register(root: &Path, patterns: &Patterns) -> Result<bool> {
    let register = fs::read_to_string(root.join(REGISTER)).context(REGISTER)?;
    let mut passed = true;
    let mut areas: Vec<&str> = HARNESS_CRATES.to_vec();
    areas.push(FRONTEND);
    for area in areas {
        for file in sources(root, area)? {
            let text = fs::read_to_string(root.join(&file)).context(&file)?;
            for line in lines(&file, &text) {
                if line.comment || line.test {
                    continue;
                }
                let pattern = if area == FRONTEND { &patterns.script_limit } else { &patterns.rust_limit };
                let Some(name) = pattern.captures(line.text).map(|captures| captures[1].to_owned()) else {
                    continue;
                };
                if Patterns::limit_name(&name, area == FRONTEND) && !register.contains(&format!("`{name}`")) {
                    passed = false;
                    println!(
                        "{}:{}: harness limit `{name}` is not in {REGISTER}: add a row with why it exists \
                         and which leading harness does the same",
                        line.file, line.number
                    );
                }
            }
        }
    }
    Ok(passed)
}

fn show(root: &Path, measure: &str, area: &str) -> Result<bool> {
    if measure == "ruleset-check" {
        let found = crate::ruleset::bundled_findings(root, area)?;
        for finding in &found {
            println!("{finding}");
        }
        println!("{} in {area}", found.len());
        return Ok(true);
    }
    let names = ruleset_names::names(root)?;
    let Some(found) = matches(root, area, &Patterns::new(), &names)?.remove(measure) else {
        crate::fail!("unknown measure {measure:?}; the measures are {:?}", MEASURES.map(|(name, _)| name));
    };
    for place in &found {
        println!("{place}");
    }
    println!("{} in {area}", found.len());
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_test_code_are_told_apart() {
        let text = "/// `name`.\nfn a() {}\n// as Python's `_x` does\n#[cfg(test)]\nmod tests {\n    fn b(_: JsonMap) {}\n}\n";
        let lines = lines("crates/x/src/a.rs", text);
        let patterns = Patterns::new();
        assert!(patterns.name_only.is_match(lines[0].text) && lines[0].comment);
        assert!(!lines[1].comment && !lines[1].test);
        assert!(patterns.python.is_match(lines[2].text));
        assert!(lines[5].test);
    }

    #[test]
    fn an_out_of_line_test_module_does_not_mark_the_rest_as_test() {
        let lines = lines("crates/x/src/a.rs", "#[cfg(test)]\nmod tests;\nfn real(_: JsonMap) {}\n");
        assert!(!lines[2].test);
    }

    #[test]
    fn limit_constants_are_recognised_by_name_and_type() {
        let patterns = Patterns::new();
        let name = |line: &str| patterns.rust_limit.captures(line).map(|c| c[1].to_owned());
        assert_eq!(name("pub const MAX_BYTES: usize = 4;").as_deref(), Some("MAX_BYTES"));
        assert_eq!(
            name("const CALL_TIMEOUT: Duration = Duration::from_secs(30);").as_deref(),
            Some("CALL_TIMEOUT")
        );
        assert_eq!(name("pub const MIGRATION_RETRY: &str = \"x\";"), None);
        assert!(
            Patterns::limit_name("KEPT_PROCESS_LIMIT", false) && !Patterns::limit_name("SEAL_PREFIX", false)
        );
        assert!(Patterns::limit_name("GM_MODE_MINIMUM_CONTEXT_TOKENS", false));
        assert!(!Patterns::limit_name("STORY_MINIMUM_WIDTH", true));
    }

    #[test]
    fn a_repeated_row_id_is_reported_with_its_lines() {
        let text =
            "| # | Change |\n| --- | --- |\n| D1 | a |\n| D2 | b |\n| D1 | c |\n| 7 | d |\n| U7 | e |\n";
        let repeated = repeated_row_ids(text);
        assert_eq!(repeated.len(), 1);
        assert_eq!(repeated["D1"], vec![3, 5]);
    }
}
