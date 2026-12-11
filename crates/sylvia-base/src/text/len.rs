//! A text's length in characters.

/// The number of code points, the length limits and positions in messages count. `str::len`
/// counts UTF-8 bytes.
pub fn len(text: &str) -> usize {
    text.chars().count()
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_code_points() {
        assert_eq!(super::len("Straße"), 6);
        assert_eq!(super::len("😀"), 1);
        assert_eq!(super::len(""), 0);
    }
}
