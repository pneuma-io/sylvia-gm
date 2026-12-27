//! Collects the fixed sentences, codes and class names in Sylvia's own source, so a problem report
//! can name an error in Sylvia's words and never in the error's (`src/sentences.rs`).
//!
//! Every string literal outside comments and tests is read. One with a few words becomes a
//! sentence: its fixed pieces around the blanks a `{...}` leaves, and where the source says it.
//!
//! The rulesets Sylvia ships refuse in sentences of their own, the `error:` lines of their rules.
//! Each of those becomes a sentence too, so a ruleset the player added or edited has none here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The releases before this one whose rules a campaign may still be on: it keeps them until the
/// player takes the update. The build reads each one's copy in `tests/fixtures/shipped-<release>`,
/// and fails when a copy is missing, says nothing, or isn't named here.
pub(super) const OLDER_RELEASES: [&str; 2] = ["0.4.1", "0.4.2"];

/// The rules file of a ruleset Sylvia ships or shipped.
#[derive(Debug)]
pub(super) struct Rules {
    /// The file's path from the repository's root.
    pub(super) name: String,
    /// The ruleset's version.
    pub(super) version: String,
    /// The release it shipped with, when that isn't this one.
    pub(super) release: Option<&'static str>,
}

/// What one or more source files say.
#[derive(Debug, Default)]
pub(super) struct Collected {
    /// A sentence's fixed pieces, with a blank between each two, and its places in the source.
    pub(super) sentences: BTreeMap<Vec<String>, Vec<String>>,
    /// Lower-case names joined by underscores, as error codes are written.
    pub(super) codes: BTreeSet<String>,
    /// Names of two or more capitalised words, as error classes are written.
    pub(super) classes: BTreeSet<String>,
}

/// The most places one sentence names.
const MOST_PLACES: usize = 3;
/// A longer literal, or one of several lines, is a prompt or a document, not an error.
const LONGEST: usize = 600;

impl Collected {
    /// Adds one Rust file's literals. `name` is its path from the repository's root.
    pub(super) fn read(&mut self, name: &str, source: &str) {
        // A checkout may end its lines `\r\n`; the compiler reads those as `\n` too, so the table
        // is the same on every system.
        for (line, text) in literals(&source.replace("\r\n", "\n")) {
            if is_code(&text) {
                self.codes.insert(text);
            } else if is_class(&text) {
                self.classes.insert(text);
            } else if let Some(pieces) = sentence(&text) {
                let places = self.sentences.entry(pieces).or_default();
                if places.len() < MOST_PLACES {
                    places.push(format!("{name}:{line}"));
                }
            }
        }
    }

    /// Adds a ruleset's refusals and returns how many lines of the file hold one. Read this
    /// release's rules before the older ones: an older line is added only when no newer one says
    /// the same.
    pub(super) fn read_rules(&mut self, rules: &Rules, source: &str) -> usize {
        let errors = errors(&rules.name, source);
        assert!(!errors.is_empty(), "{} says no refusal", rules.name);
        let mut found: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
        for (line, text) in &errors {
            let place = format!("{}:{line}", rules.name);
            let pieces = sentence(text).filter(|_| !text.contains("{{")).unwrap_or_else(|| {
                panic!("{place}: a problem report can't name a refusal written like this: {text:?}")
            });
            found.entry(pieces).or_default().push(format!("{place} (rules {})", rules.version));
        }
        for (pieces, lines) in found {
            if rules.release.is_none() || !self.sentences.contains_key(&pieces) {
                let places = self.sentences.entry(pieces).or_default();
                places.extend(lines);
                places.truncate(MOST_PLACES);
            }
        }
        errors.len()
    }

    /// The tables `src/sentences.rs` includes.
    pub(super) fn to_rust(&self) -> String {
        let mut out = String::from("pub static SENTENCES: &[Sentence] = &[\n");
        for (pieces, places) in &self.sentences {
            out.push_str(&format!(
                "    Sentence {{ pieces: &{pieces:?}, text: {:?}, source: {:?} }},\n",
                pieces.join(BLANK),
                places.join(" or "),
            ));
        }
        out.push_str("];\n");
        for (table, values) in [("CODES", &self.codes), ("CLASSES", &self.classes)] {
            out.push_str(&format!("pub static {table}: &[&str] = &[\n"));
            for value in values {
                out.push_str(&format!("    {value:?},\n"));
            }
            out.push_str("];\n");
        }
        out
    }
}

/// The rules files to read, this release's first. A file that should be there and isn't fails.
pub(super) fn rules_files(root: &Path) -> Vec<Rules> {
    let mut files = Vec::new();
    let mut of_release = |release: Option<&'static str>| {
        let shipped = release.map_or_else(String::new, |release| format!("{SHIPPED}{release}/"));
        let before = files.len();
        for folder in folders(&root.join(&shipped).join("rulesets")) {
            let name = format!("{shipped}rulesets/{folder}");
            match RULES.iter().map(|file| format!("{name}/{file}")).find(|name| root.join(name).is_file()) {
                Some(file) => {
                    files.push(Rules { version: version(root, &name, &file), name: file, release });
                }
                // An older copy may hold only the package. It says nothing new while this
                // release ships the same version.
                None => {
                    let now: &Rules = files
                        .iter()
                        .find(|rules| rules.name.starts_with(&format!("rulesets/{folder}/")))
                        .unwrap_or_else(|| panic!("{name} has no rules file"));
                    let same = root.join(format!("{name}/{folder}-{}.sylvia-gm-package", now.version));
                    assert!(
                        same.is_file(),
                        "{name} is another version than this release's: add its rules file"
                    );
                }
            }
        }
        assert!(files.len() > before, "{shipped}rulesets has no rules file");
    };
    of_release(None);
    OLDER_RELEASES.iter().for_each(|release| of_release(Some(release)));
    let (copies, start) = SHIPPED.rsplit_once('/').expect("a folder and the start of a name");
    for release in folders(&root.join(copies)).iter().filter_map(|folder| folder.strip_prefix(start)) {
        assert!(OLDER_RELEASES.contains(&release), "name {release} in OLDER_RELEASES (build_sentences.rs)");
    }
    files
}

/// Where the copies of what older releases shipped are.
const SHIPPED: &str = "tests/fixtures/shipped-";
/// A ruleset's rules: the file its package holds, or the source its package was built from.
const RULES: [&str; 2] = ["runtime/ruleset.yaml", "ruleset-source.yaml"];

fn folders(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    let paths = entries.map(|entry| entry.expect("a folder's entry").path());
    let mut names: Vec<String> = paths
        .filter(|path: &PathBuf| path.is_dir())
        .map(|path| path.file_name().expect("a name").to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A ruleset's version, from its package's record or, without one, from its source.
fn version(root: &Path, folder: &str, rules: &str) -> String {
    let record = root.join(folder).join("package-record.json");
    let (path, before) =
        if record.is_file() { (record, "  \"version\": \"") } else { (root.join(rules), "version: ") };
    let text = std::fs::read_to_string(&path).expect("a readable file");
    let versions: Vec<&str> = text.lines().filter_map(|line| line.strip_prefix(before)).collect();
    let [version] = versions[..] else { panic!("{folder} states its version {} times", versions.len()) };
    let version = version.trim_end_matches(['"', ',']);
    assert!(version.chars().all(|c| c.is_ascii_digit() || c == '.'), "{folder}: version {version:?}");
    version.to_owned()
}

/// Each `error:` of a rules file with its 1-based line. The rules are written by one tool: a value
/// is plain or in single quotes, and goes on in deeper lines. Any other form fails the build.
fn errors(name: &str, source: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = source.lines().collect();
    let depth = |line: &str| line.len() - line.trim_start().len();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let written = line.trim_start_matches([' ', '-']);
        let Some(first) = written.strip_prefix("error:") else { continue };
        let indent = line.len() - written.len();
        let goes_on = |line: &&&str| !line.trim().is_empty() && depth(line) > indent;
        let more = lines[at + 1..].iter().take_while(goes_on);
        let value: Vec<&str> = std::iter::once(first)
            .chain(more.copied())
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        let value = value.join(" ");
        let text = match value.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')) {
            Some(quoted) => quoted.replace("''", "'"),
            None => value,
        };
        let plain = !text.starts_with(['"', '|', '>', '&', '*', '!', '[', '{', '%', '@', '`', '\'', '#']);
        // A text may start with a blank, but only in quotes.
        assert!(plain || first.trim_start().starts_with('\''), "{name}:{}: can't read {text:?}", at + 1);
        found.push((at + 1, text));
    }
    found
}

/// What a report shows where an error named something.
pub(super) const BLANK: &str = "[...]";

fn is_code(text: &str) -> bool {
    text.len() <= 64
        && text.contains('_')
        && text.split('_').all(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

fn is_class(text: &str) -> bool {
    text.len() <= 64
        && text.starts_with(|c: char| c.is_ascii_uppercase())
        && text.chars().all(|c| c.is_ascii_alphanumeric())
        && text.chars().filter(char::is_ascii_uppercase).count() >= 2
        && text.chars().any(|c| c.is_ascii_lowercase())
}

/// The fixed pieces of a literal that reads as a sentence: two words or more, on one line.
fn sentence(text: &str) -> Option<Vec<String>> {
    if text.len() > LONGEST || !text.contains(' ') || text.contains('\n') {
        return None;
    }
    let pieces = pieces(text);
    let fixed = pieces.join(" ");
    let words =
        fixed.split(|c: char| !c.is_ascii_alphabetic()).filter(|word| word.len() >= 2).collect::<Vec<_>>();
    (words.len() >= 2 && words.iter().map(|word| word.len()).sum::<usize>() >= 8).then_some(pieces)
}

/// Splits a format string at its `{...}` blanks. `{{` and `}}` are the braces themselves.
fn pieces(text: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let piece = pieces.last_mut().expect("never empty");
        match c {
            '{' | '}' if rest.peek() == Some(&c) => {
                rest.next();
                piece.push(c);
            }
            '{' => {
                for inner in rest.by_ref() {
                    if inner == '}' {
                        break;
                    }
                }
                pieces.push(String::new());
            }
            _ => piece.push(c),
        }
    }
    pieces
}

/// Every string literal with its 1-based line, outside comments and `#[cfg(test)]` modules.
fn literals(source: &str) -> Vec<(usize, String)> {
    let text: Vec<char> = source.chars().collect();
    let mut found = Vec::new();
    let (mut at, mut line) = (0, 1);
    // A test module's literals are dropped: its first one, and the braces open inside it.
    let mut tests: Option<(usize, usize)> = None;
    while at < text.len() {
        if tests.is_none() {
            if let Some(body) = test_module(&text, at) {
                line += text[at..body].iter().filter(|c| **c == '\n').count();
                tests = Some((found.len(), 0));
                at = body;
            }
        }
        let next = text.get(at + 1).copied();
        match text[at] {
            '\n' => line += 1,
            '{' => {
                if let Some((_, depth)) = &mut tests {
                    *depth += 1;
                }
            }
            '}' => {
                if let Some((first, depth)) = &mut tests {
                    *depth -= 1;
                    if *depth == 0 {
                        found.truncate(*first);
                        tests = None;
                    }
                }
            }
            '/' if next == Some('/') => {
                while at < text.len() && text[at] != '\n' {
                    at += 1;
                }
                continue;
            }
            '/' if next == Some('*') => {
                let mut depth = 0;
                while at < text.len() {
                    match (text[at], text.get(at + 1)) {
                        ('/', Some('*')) => {
                            depth += 1;
                            at += 1;
                        }
                        ('*', Some('/')) => {
                            depth -= 1;
                            at += 1;
                        }
                        ('\n', _) => line += 1,
                        _ => {}
                    }
                    at += 1;
                    if depth == 0 {
                        break;
                    }
                }
                continue;
            }
            // `'"'` and `'\''`; a lifetime has no closing quote so near.
            '\'' if next == Some('\\') => at += 3,
            '\'' if text.get(at + 2) == Some(&'\'') => at += 2,
            'r' if matches!(next, Some('"' | '#')) && !in_word(&text, at) => {
                let hashes = text[at + 1..].iter().take_while(|c| **c == '#').count();
                if text.get(at + 1 + hashes) == Some(&'"') {
                    let start = at + 2 + hashes;
                    let mut end = start;
                    while end < text.len()
                        && !(text[end] == '"'
                            && text[end + 1..].iter().take(hashes).filter(|c| **c == '#').count() == hashes)
                    {
                        end += 1;
                    }
                    let value: String = text[start..end.min(text.len())].iter().collect();
                    let lines = value.matches('\n').count();
                    found.push((line, value));
                    line += lines;
                    at = end + hashes;
                }
            }
            '"' => {
                let started = line;
                let mut value = String::new();
                at += 1;
                while at < text.len() && text[at] != '"' {
                    if text[at] == '\\' {
                        at += 1;
                        match text.get(at) {
                            Some('n') => value.push('\n'),
                            Some('t') => value.push('\t'),
                            Some('\n') => {
                                line += 1;
                                while text.get(at + 1).is_some_and(|c| c.is_whitespace()) {
                                    at += 1;
                                    line += usize::from(text[at] == '\n');
                                }
                            }
                            Some('u') => {
                                let digits: String = text[at + 1..]
                                    .iter()
                                    .skip(1)
                                    .take_while(|c| c.is_ascii_hexdigit())
                                    .collect();
                                value.extend(u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32));
                                at += digits.len() + 2;
                            }
                            Some(other) => value.push(*other),
                            None => {}
                        }
                    } else {
                        line += usize::from(text[at] == '\n');
                        value.push(text[at]);
                    }
                    at += 1;
                }
                found.push((started, value));
            }
            _ => {}
        }
        at += 1;
    }
    found
}

/// Whether the character at `at` continues a name, as the `r` of `for` does.
fn in_word(text: &[char], at: usize) -> bool {
    at > 0 && (text[at - 1].is_alphanumeric() || text[at - 1] == '_')
}

/// Where the body of a `#[cfg(test)]` module opens, when `at` starts one.
fn test_module(text: &[char], at: usize) -> Option<usize> {
    const MARK: &str = "#[cfg(test)]";
    if text[at] != '#' || !text[at..].iter().copied().take(MARK.len()).eq(MARK.chars()) {
        return None;
    }
    let rest = &text[at + MARK.len()..];
    let opens = rest.iter().position(|c| matches!(c, '{' | ';'))?;
    let head: String = rest[..opens].iter().collect();
    let head = head.trim();
    let module = ["mod ", "pub mod ", "pub(crate) mod "].iter().any(|start| head.starts_with(start));
    (rest[opens] == '{' && module).then_some(at + MARK.len() + opens)
}
