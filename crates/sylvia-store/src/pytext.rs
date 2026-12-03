//! The few Python text and value conversions the store's checks depend on.
//!
//! Python's whitespace set, `strip` and `casefold` are the shared ones in `sylvia_base::pystr`. Values
//! read from SQLite are read by type in [`crate::rows`]; only `strip` and the normalized casefold the
//! schema identity uses are left here.

use sylvia_base::pystr;

/// Python's `str.strip()` with no arguments.
pub fn py_strip(text: &str) -> &str {
    pystr::strip(text)
}

/// `" ".join(text.split()).casefold()`.
pub fn normalized_casefold(text: &str) -> String {
    let words: Vec<&str> = text.split(pystr::is_space).filter(|word| !word.is_empty()).collect();
    pystr::casefold(&words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_and_split_follow_python() {
        assert_eq!(py_strip("\u{1c} x \u{85}"), "x");
        assert_eq!(normalized_casefold("CREATE\u{1f}TABLE  T (\n A )"), "create table t ( a )");
        assert_eq!(normalized_casefold("Stra\u{df}e \u{212a}"), "strasse k");
        assert_eq!(normalized_casefold("\u{c9}"), "\u{e9}");
    }
}
