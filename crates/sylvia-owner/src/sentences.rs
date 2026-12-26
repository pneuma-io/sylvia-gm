//! Sylvia's own sentences, codes and class names, and the refusals of the rulesets it ships,
//! collected from its source by the build (`build_sentences.rs`).
//!
//! An error's message can hold a character's name or a line of the story. A problem report never
//! shows the message: it looks up which of these sentences the message is, and shows that, with
//! the blanks empty. So whatever an error says, a report can only say what is in this table, and
//! an error added later is covered without anything being written for it.

/// One sentence of the source.
#[derive(Debug, PartialEq, Eq)]
pub struct Sentence {
    /// The fixed text, with a blank between each two pieces.
    pieces: &'static [&'static str],
    /// The sentence with `[...]` for each blank.
    pub text: &'static str,
    /// Where the source says it, as `crates/<crate>/src/<file>.rs:<line>`, or the ruleset's file
    /// and line with its version.
    pub source: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/sentences.rs"));

impl Sentence {
    /// What fills this sentence's blank in the message, for a sentence with only one.
    fn filling<'a>(&self, message: &'a str) -> Option<&'a str> {
        let [first, last] = self.pieces else { return None };
        message.strip_prefix(first)?.strip_suffix(last)
    }

    /// Whether the message is this sentence with something in each blank.
    fn says(&self, message: &str) -> bool {
        let [first, middle @ .., last] = self.pieces else {
            return self.pieces.first().is_some_and(|only| *only == message);
        };
        let Some(mut rest) = message.strip_prefix(first).and_then(|rest| rest.strip_suffix(last)) else {
            return false;
        };
        for piece in middle {
            let Some(at) = rest.find(piece) else { return false };
            rest = &rest[at + piece.len()..];
        }
        true
    }

    fn fixed(&self) -> usize {
        self.pieces.iter().map(|piece| piece.len()).sum()
    }
}

/// What a message says in Sylvia's own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said {
    pub sentence: &'static Sentence,
    /// The sentence that fills the first one's only blank, when that is Sylvia's own too: an error
    /// often begins with what became of the player's message.
    pub inside: Option<&'static Sentence>,
}

impl Said {
    /// The words, with `[...]` for each blank nothing of Sylvia's fills. A message that is these
    /// words says the same.
    pub fn text(&self) -> String {
        match (self.sentence.pieces, self.inside) {
            ([first, last], Some(inside)) => format!("{first}{}{last}", inside.text),
            _ => self.sentence.text.to_owned(),
        }
    }
}

/// What a message says, if it is one of the sentences.
pub fn of_message(message: &str) -> Option<Said> {
    let sentence = closest(message)?;
    Some(Said { sentence, inside: sentence.filling(message).and_then(closest) })
}

/// The sentence a message is: the one with the most fixed text, when several fit.
fn closest(message: &str) -> Option<&'static Sentence> {
    SENTENCES.iter().filter(|sentence| sentence.says(message)).max_by_key(|sentence| sentence.fixed())
}

/// The source's own copy of an error code, if it uses it.
pub fn code(value: &str) -> Option<&'static str> {
    CODES.binary_search(&value).ok().map(|at| CODES[at])
}

/// The source's own copy of an error class name, if it uses it.
pub fn class(value: &str) -> Option<&'static str> {
    CLASSES.binary_search(&value).ok().map(|at| CLASSES[at])
}

#[cfg(test)]
#[path = "../build_sentences.rs"]
mod collect;

#[cfg(test)]
mod tests {
    use super::collect::{rules_files, Collected, Rules, OLDER_RELEASES};
    use super::*;
    use crate::util::source_root;
    use std::path::Path;
    use sylvia_base::yaml::{self, NodeKind};

    #[test]
    fn a_message_is_shown_as_the_sources_sentence_with_its_blanks_empty() {
        static REACH: Sentence = Sentence {
            pieces: &["", " can't reach ", "."],
            text: "[...] can't reach [...].",
            source: "a.rs:1",
        };
        assert!(REACH.says("Mira Vale can't reach the Drowned Gate."));
        assert!(!REACH.says("Mira Vale can reach the Drowned Gate."));
        assert!(!REACH.says("Mira Vale can't reach the Drowned Gate"));
        // The two ends may not share text.
        static ENDS: Sentence = Sentence { pieces: &["aba", "aba"], text: "aba[...]aba", source: "a.rs:2" };
        assert!(!ENDS.says("aba"));
        assert!(ENDS.says("abaaba"));
    }

    #[test]
    fn every_kind_of_literal_is_read_where_it_stands() {
        let source = r##"
// "A comment is not a sentence."
/* "Nor is /* a nested */ one." */
fn f<'a>(x: &'a str) -> char { let _ = '"'; let _ = '\''; '"' }
const A: &str = "The name {name:?} holds \"{{\" too";
const TWO: &str = "A document of
two lines";
const B: &str = r#"A "raw" sentence here"#; const C: &str = "It goes \
    on after the break";
const D: (&str, &str) = ("stale_revision", "StaleRevision");
#[cfg(test)]
mod tests {
    const E: &str = "A sentence only a test says";
    const SOURCE: &str = r#"
}
"#;
    const AFTER: &str = "A sentence the test says last";
}
const F: &str = "After the tests module";
const G: &str = "short";
"##;
        let mut found = Collected::default();
        found.read("x.rs", source);
        let sentences: Vec<(String, String)> =
            found.sentences.iter().map(|(pieces, at)| (pieces.join("|"), at.join(" "))).collect();
        let expected = [
            ("A \"raw\" sentence here", "x.rs:8"),
            ("After the tests module", "x.rs:19"),
            ("It goes on after the break", "x.rs:8"),
            ("The name | holds \"{\" too", "x.rs:5"),
        ];
        assert_eq!(sentences, expected.map(|(text, at)| (text.to_owned(), at.to_owned())));
        assert!(found.codes.contains("stale_revision") && found.classes.contains("StaleRevision"));
        let table = found.to_rust();
        assert!(table.contains(r#"text: "The name [...] holds \"{\" too", source: "x.rs:5""#), "{table}");
        // The same source checked out with Windows' line endings.
        assert!(!source.contains('\r'));
        let mut windows = Collected::default();
        windows.read("x.rs", &source.replace('\n', "\r\n"));
        assert_eq!(windows.to_rust(), table);
    }

    #[test]
    fn the_table_holds_sylvias_sentences_and_nothing_only_a_test_says() {
        assert!(SENTENCES.len() > 1000, "{}", SENTENCES.len());
        assert_eq!(
            of_message("Unsupported owner method: Mira Vale's secret").map(|said| said.text()).as_deref(),
            Some("Unsupported owner method: [...]")
        );
        // One of Sylvia's sentences inside another is shown, and still nothing of what neither says.
        let both = "Your message was saved. Unsupported owner method: Mira Vale's secret";
        let said = of_message(both).unwrap().text();
        assert_eq!(said, "Your message was saved. Unsupported owner method: [...]");
        assert_eq!(of_message(&said).unwrap().text(), said);
        assert!(of_message("Mira Vale walks into the Drowned Gate and sings").is_none());
        assert_eq!(code("stale_revision"), Some("stale_revision"));
        assert_eq!(code("mira_vale"), None);
        assert_eq!(class("CommandRejected"), Some("CommandRejected"));
    }

    /// Every `error:` in a ruleset's file as the YAML reader sees it.
    fn refusals(source: &str) -> Vec<String> {
        let graph = yaml::parse(source).unwrap().graph;
        let text = |id| match &graph.node(id).kind {
            NodeKind::Scalar(text) => Some(text.clone()),
            _ => None,
        };
        let entries = graph.nodes.iter().filter_map(|node| match &node.kind {
            NodeKind::Mapping(entries) => Some(entries),
            _ => None,
        });
        let errors = entries.flatten().filter(|(key, _)| text(*key).as_deref() == Some("error"));
        errors.map(|(_, value)| text(*value).expect("a refusal is a text")).collect()
    }

    #[test]
    fn every_refusal_of_a_shipped_ruleset_is_known_and_what_fills_its_blanks_is_not_shown() {
        let name = "Mira Vale";
        let blank = regex::Regex::new(r"\{[^{}]*\}").unwrap();
        let mut with_blanks = 0;
        for rules in rules_files(&source_root()) {
            let source = std::fs::read_to_string(source_root().join(&rules.name)).unwrap();
            let refusals = refusals(&source);
            assert_eq!(Collected::default().read_rules(&rules, &source), refusals.len(), "{}", rules.name);
            for refusal in refusals {
                let shown = blank.replace_all(&refusal, "[...]");
                with_blanks += usize::from(shown != refusal);
                let said = of_message(&blank.replace_all(&refusal, name)).unwrap();
                assert_eq!(said.text(), shown);
                assert!(!said.text().contains(name));
                // The same rule in a ruleset the player edited.
                let edited = of_message(&format!("{name}: {refusal} {name}"));
                assert!(edited.is_none_or(|said| !said.text().contains(name)));
            }
        }
        assert!(with_blanks > 0);
    }

    #[test]
    fn a_source_is_a_file_of_the_repository_and_a_line() {
        let place = regex::Regex::new(
            r"^((crates|src-tauri)/[\w./-]+\.rs:\d+|(tests/fixtures/shipped-[\d.]+/)?rulesets/[\w./-]+\.yaml:\d+ \(rules [\d.]+\))$",
        )
        .unwrap();
        let private = regex::Regex::new(r"(?i)\b[a-z]:[\\/]\w|/home/|[\\/]users[\\/]").unwrap();
        for sentence in SENTENCES {
            assert!(sentence.source.split(" or ").all(|at| place.is_match(at)), "{sentence:?}");
            assert!(!private.is_match(sentence.source) && !private.is_match(sentence.text), "{sentence:?}");
        }
        // A release whose every refusal this one still says adds no sentence, and that is right. Its
        // copy is still read: the test above looks up every refusal of every file the build reads.
        let read = rules_files(&source_root());
        for older in OLDER_RELEASES {
            let copy = format!("tests/fixtures/shipped-{older}/rulesets/");
            assert!(read.iter().any(|rules| rules.name.starts_with(&copy)), "{older}");
        }
    }

    fn fails(run: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let panic = std::panic::catch_unwind(run).unwrap_err();
        panic.downcast::<String>().map(|said| *said).unwrap()
    }

    #[test]
    fn a_build_without_an_expected_ruleset_fails() {
        let root = std::env::temp_dir().join(format!("sylvia-rules-{}", std::process::id()));
        let write = |name: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "version: 1.0.0\n").unwrap();
        };
        write("rulesets/cards/ruleset-source.yaml");
        write("rulesets/dice/ruleset-source.yaml");
        std::fs::create_dir_all(root.join("tests/fixtures")).unwrap();
        let read = |root: &Path| rules_files(root).len();
        let older = OLDER_RELEASES[0];
        assert!(fails(|| _ = read(&root)).contains(&format!("shipped-{older}")));
        for older in OLDER_RELEASES {
            write(&format!("tests/fixtures/shipped-{older}/rulesets/cards/ruleset-source.yaml"));
            write(&format!("tests/fixtures/shipped-{older}/rulesets/dice/ruleset-source.yaml"));
        }
        let all = 2 * (1 + OLDER_RELEASES.len());
        assert_eq!(read(&root), all);
        // Only the package, of another version than this release's.
        let copy = root.join(format!("tests/fixtures/shipped-{older}/rulesets/dice"));
        std::fs::remove_file(copy.join("ruleset-source.yaml")).unwrap();
        assert!(fails(|| _ = read(&root)).contains("add its rules file"));
        std::fs::write(copy.join("dice-1.0.0.sylvia-gm-package"), "").unwrap();
        assert_eq!(read(&root), all - 1);
        // No rules at all.
        let cards = root.join(format!("tests/fixtures/shipped-{older}/rulesets/cards"));
        std::fs::remove_dir_all(&cards).unwrap();
        assert!(fails(|| _ = read(&root)).contains("has no rules file"));
        write(&format!("tests/fixtures/shipped-{older}/rulesets/cards/ruleset-source.yaml"));
        // A copy the list doesn't name.
        write("tests/fixtures/shipped-9.9.9/rulesets/dice/ruleset-source.yaml");
        assert!(fails(|| _ = read(&root)).contains("name 9.9.9 in OLDER_RELEASES"));
        std::fs::remove_dir_all(&root).unwrap();

        let rules = |release| Rules { name: "dice.yaml".into(), version: "1.0.0".into(), release };
        let collect = |source: &str| fails(|| _ = Collected::default().read_rules(&rules(None), source));
        assert!(collect("version: 1.0.0\n").contains("says no refusal"));
        assert!(collect("- error: \"The dice can't be thrown.\"\n").contains("dice.yaml:1: can't read"));
        assert!(collect("- error: No.\n").contains("dice.yaml:1"));

        // Folded, quoted and with a blank; an older release adds only what this one doesn't say.
        let source = "- error: The dice\n    can't be thrown.\n- error: '{who} hasn''t thrown the dice.'\n";
        let mut found = Collected::default();
        assert_eq!(found.read_rules(&rules(None), source), 2);
        let table = found.to_rust();
        assert!(table.contains(r#"text: "The dice can't be thrown.", source: "dice.yaml:1 (rules 1.0.0)""#));
        assert!(table.contains(r#"text: "[...] hasn't thrown the dice.""#), "{table}");
        found.read_rules(&rules(Some(older)), source);
        assert_eq!(found.to_rust(), table);
    }
}
