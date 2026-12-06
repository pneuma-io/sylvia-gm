//! Whitespace: one character, and trimming a text at its ends.
//!
//! Sylvia's whitespace is Unicode's `White_Space` property (`char::is_whitespace`: the ASCII
//! space, tab, line feed, vertical tab, form feed and carriage return, NEL, the no-break and other
//! Unicode spaces, and the line and paragraph separators) plus the four information separators
//! U+001C to U+001F. Counting those keeps a name or label made of them refused as blank, and
//! authors' patterns' `\s` as it was in 0.4.1.

/// One whitespace character.
pub fn is_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// A nonempty text of whitespace only.
pub fn isspace(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_space)
}

/// `text` without whitespace at either end.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text` without whitespace at its start.
pub fn lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `text` without whitespace at its end.
pub fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_whitespace_and_the_information_separators_are_trimmed() {
        assert_eq!(strip(" \t\u{a0}a b\u{3000}\u{2028}\n"), "a b");
        assert_eq!(strip("\u{200b}a"), "\u{200b}a");
        assert_eq!(rstrip(" a\u{3000}"), " a");
        assert_eq!(lstrip("\u{85}a "), "a ");
        assert!(isspace("\u{2028} \t") && !isspace("") && !isspace(" a"));
        assert_eq!(strip("\x1c a \x1f"), "a");
        assert!(isspace("\x1e\u{2028}"));
        assert!(!is_space('\u{180e}') && !is_space('\u{200b}'));
    }
}
