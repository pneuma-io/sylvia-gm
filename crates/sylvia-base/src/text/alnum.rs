//! Letters and digits, for one character.

/// A letter or digit: Unicode's `Alphabetic` or `Numeric` (`char::is_alphanumeric`).
pub fn is_alnum(character: char) -> bool {
    character.is_alphanumeric()
}

#[cfg(test)]
mod tests {
    #[test]
    fn letters_and_digits() {
        for character in ['a', 'Z', '5', 'é', 'Δ', '漢', '٣', '½'] {
            assert!(super::is_alnum(character), "{character}");
        }
        for character in [' ', '_', '-', '\'', '’'] {
            assert!(!super::is_alnum(character), "{character}");
        }
    }
}
