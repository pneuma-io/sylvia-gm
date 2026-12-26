//! Sylvia's own sentences, codes and class names, collected from its source by the build
//! (`build_sentences.rs`).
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
    /// Where the source says it, as `crates/<crate>/src/<file>.rs:<line>`.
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
    use super::collect::Collected;
    use super::*;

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
}
