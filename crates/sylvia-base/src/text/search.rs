//! Case-insensitive literal search (the `regex` crate's Unicode simple case folding).

/// The character index where `literal` first occurs in `text` at or after the character index
/// `pos`, ignoring case; `None` when it does not.
pub fn ignorecase_search(text: &str, literal: &str, pos: usize) -> Option<usize> {
    let start = if pos == 0 { 0 } else { text.char_indices().nth(pos).map(|(at, _)| at)? };
    let pattern = regex::RegexBuilder::new(&regex::escape(literal)).case_insensitive(true).build().ok()?;
    let found = pattern.find_at(text, start)?;
    Some(text[..found.start()].chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_search_ignores_case() {
        let cases: [(&str, &str, usize, Option<usize>); 10] = [
            ("The Kelvin \u{212a} is cold", "kelvin k", 0, Some(4)),
            ("\u{17f}top sTop", "STOP", 0, Some(0)),
            // Dotless and dotted i fold apart (Unicode simple folding; 0.4.1 matched them).
            ("dotless \u{131} I i", "I", 8, Some(10)),
            ("\u{b5} micro \u{3bc}", "\u{39c}", 0, Some(0)),
            ("\u{1c5} \u{1c6} \u{1c4}", "\u{1c6}", 0, Some(0)),
            ("no match here", "zzz", 0, None),
            ("Ab aB ab", "AB", 3, Some(3)),
            ("x", "x", 5, None),
            ("a.b a-b", "A-B", 0, Some(4)),
            ("Ünïcödé ünïcödé", "ÜNÏCÖDÉ", 1, Some(8)),
        ];
        for (text, literal, pos, expected) in cases {
            assert_eq!(ignorecase_search(text, literal, pos), expected, "{text:?} {literal:?} {pos}");
        }
    }
}
