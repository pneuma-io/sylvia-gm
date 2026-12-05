//! Text replacement and case-insensitive search.
//!
//! - [`parse_template`] and [`expand`]: a replacement text, inserted as it is written. 0.4.1 read
//!   it as a Python `re.sub` template, so a backslash in a Plan title was an escape (`\n` became
//!   a new line) or refused (`bad escape \q`); Sylvia now keeps the title as written
//!   (`docs/rust-port/differences.md`, "Text and numbers").
//! - [`ignorecase_search`]: where a literal first occurs in a text, ignoring case (the `regex`
//!   crate's Unicode simple case folding).
//!
//! The old name stays until the final clean-up sweep (#636).

/// One part of a parsed template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Literal(String),
    Group(usize),
}

/// A refused template. Kept for its callers' error paths; [`parse_template`] no longer refuses
/// any text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateError {
    pub class: &'static str,
    pub message: String,
}

/// `source` as one literal piece: inserted as written, backslashes included. `groups` is kept for
/// the callers' signature.
pub fn parse_template(source: &str, groups: usize) -> Result<Vec<Piece>, TemplateError> {
    let _ = groups;
    Ok(vec![Piece::Literal(source.to_owned())])
}

/// The text a parsed template gives for one match, whose groups are `groups[0]` (the whole
/// match) onward.
pub fn expand(pieces: &[Piece], groups: &[&str]) -> String {
    pieces
        .iter()
        .map(|piece| match piece {
            Piece::Literal(text) => text.as_str(),
            Piece::Group(index) => groups[*index],
        })
        .collect()
}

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
    fn a_template_is_inserted_as_written() {
        for title in ["Plain", r"C:\maps\new", r"a \1 \g<0> \q", "trailing \\"] {
            let pieces = parse_template(title, 0).unwrap();
            assert_eq!(expand(&pieces, &["whole"]), title);
        }
    }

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
