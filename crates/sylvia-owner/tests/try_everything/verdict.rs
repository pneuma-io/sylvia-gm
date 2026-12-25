//! The check's failure names, what counts as player text showing engine words, and how a
//! failure's cause is written so the same cause is counted once.
//!
//! `engine_words` judges the owner's own text: the refusal, pause and control text exactly as the
//! owner returns it, not the page's rewording of it. The page matching text to rewrite it
//! (`panelPlayerReason` in `game-panels.js`) is itself one of the causes the check looks for, so
//! the check must not copy it: a reason is fit for a player when the owner writes it that way.

use crate::common::{ALLY, CAMPAIGN, ENEMY, HERO, OWNER, SESSION};

/// Every failure the check names (design F1), plus the GM stand-in's result and the bucket for
/// what it can't yet classify.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// The projection offers it; the owner's own check refuses it.
    OfferedRefused,
    /// The owner's check and the run disagree: checked yes then refused, or checked no then
    /// committed.
    CheckedThenRefused,
    /// A step the tool accepted that didn't commit.
    AcceptedThenFailed,
    /// After the run nothing gets out: not the player's controls, not a Game Master decision.
    Jam,
    /// A waiting state with no lit way out on the page.
    NoExit,
    /// Text the player reads holds a snake_case word, a long decimal or an internal phrase.
    EngineWords,
    /// A control the projection doesn't offer, whose tool commits when called for the character.
    HiddenCapability,
    /// Only a Game Master decision gets out (reported apart from `jam`).
    NeedsGm,
    /// A failure the check can't yet name, kept with its example.
    Unclassified,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::OfferedRefused,
        Kind::CheckedThenRefused,
        Kind::AcceptedThenFailed,
        Kind::Jam,
        Kind::NoExit,
        Kind::EngineWords,
        Kind::HiddenCapability,
        Kind::NeedsGm,
        Kind::Unclassified,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::OfferedRefused => "offered_refused",
            Kind::CheckedThenRefused => "checked_then_refused",
            Kind::AcceptedThenFailed => "accepted_then_failed",
            Kind::Jam => "jam",
            Kind::NoExit => "no_exit",
            Kind::EngineWords => "engine_words",
            Kind::HiddenCapability => "hidden_capability",
            Kind::NeedsGm => "needs_gm",
            Kind::Unclassified => "unclassified",
        }
    }
}

/// Internal phrases the owner puts in player text today.
const INTERNAL_PHRASES: [&str; 7] = [
    "Native action",
    "Required Ruleset decision",
    "Panel action",
    "Ruleset",
    "schema",
    "Tool parameters",
    "package",
];

/// Whether text a player reads shows engine words.
pub fn engine_words(text: &str) -> bool {
    let snake = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|word| {
        word.contains('_') && word.chars().any(|c| c.is_ascii_lowercase()) && !word.starts_with('_')
    });
    let decimal = text.split(|c: char| !(c.is_ascii_digit() || c == '.')).any(|number| {
        number.split_once('.').is_some_and(|(whole, fraction)| !whole.is_empty() && fraction.len() >= 3)
    });
    snake || decimal || INTERNAL_PHRASES.iter().any(|phrase| text.contains(phrase))
}

/// A cause as one line: numbers become `#` and the harness's own identities become their part,
/// so the same cause in different characters, levels and places reads the same.
pub fn cause(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut digits = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
            continue;
        }
        if digits && c == '.' {
            continue;
        }
        digits = false;
        out.push(c);
    }
    let mut out = out.replace('\n', " ");
    for (id, part) in [
        (ENEMY.replace(|c: char| c.is_ascii_digit(), "#"), "<enemy>"),
        (CAMPAIGN.to_owned(), "<campaign>"),
        (SESSION.to_owned(), "<session>"),
        (OWNER.to_owned(), "<owner>"),
    ] {
        out = out.replace(&id, part);
    }
    for (id, part) in [(HERO, "<character>"), (ALLY, "<ally>")] {
        out = replace_word(&out, id, part);
    }
    let mut short: String = out.chars().take(300).collect();
    if out.chars().count() > 300 {
        short.push('…');
    }
    short
}

/// Replaces `word` where it stands as a whole word.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(found) = rest.find(word) {
        let before = rest[..found].chars().next_back();
        let after = rest[found + word.len()..].chars().next();
        let edge = |c: Option<char>| c.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'));
        out.push_str(&rest[..found]);
        out.push_str(if edge(before) && edge(after) { with } else { word });
        rest = &rest[found + word.len()..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn causes_read_the_same_across_numbers_and_identities() {
        assert_eq!(cause("hero has 12.5 ft left near enemy-1"), "<character> has # ft left near <enemy>");
        assert_eq!(cause("heroic"), "heroic");
        assert!(engine_words("needs spell_slot"));
        assert!(engine_words("moved 4.99999 ft"));
        assert!(!engine_words("Move 5 ft"));
    }
}
