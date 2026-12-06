//! Case-insensitive matching and upper case.
//!
//! [`casefold`] is Unicode's full default case folding (the `caseless` crate), so one character
//! can become several (`ß` folds to `ss`, `ﬁ` to `fi`). [`upper`] is Rust's full upper-case
//! mapping (`ß` becomes `SS`). Both follow the Unicode version of their crate and of Rust, not
//! 0.4.1's Unicode 15.0 (`docs/rust-port/differences.md`, "Text and numbers").

use caseless::Caseless;

/// `text` case-folded, for comparing names without regard to case.
pub fn casefold(text: &str) -> String {
    caseless::default_case_fold_str(text)
}

/// What [`casefold`] turns one character into, or `None` when it is unchanged.
pub fn casefold_char(character: char) -> Option<String> {
    let folded: String = std::iter::once(character).default_case_fold().collect();
    let mut chars = folded.chars();
    (chars.next() != Some(character) || chars.next().is_some()).then_some(folded)
}

/// `text` in upper case.
pub fn upper(text: &str) -> String {
    text.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_uses_full_mappings() {
        assert_eq!(casefold("Straße ǅ ﬁ İ"), "strasse ǆ fi i\u{307}");
        assert_eq!(casefold("ABC xyz"), "abc xyz");
        assert_eq!(upper("straße ı ﬀ"), "STRASSE I FF");
        assert_eq!(casefold_char('ß').as_deref(), Some("ss"));
        assert_eq!(casefold_char('A').as_deref(), Some("a"));
        assert_eq!(casefold_char('a'), None);
        assert_eq!(casefold_char('ʼ'), None);
    }
}
