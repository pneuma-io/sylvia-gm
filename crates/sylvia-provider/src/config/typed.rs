//! Typed reads of settings and owner-request values (#628): what counts as given, a flag, and the
//! text of a value, without Python's truthiness or `str()`.

use sylvia_base::pyyaml::Data;

/// Whether an owner-request field was given: anything but `null`, empty text or an empty
/// mapping. A given value of the wrong type is then refused by the field's own check.
pub(crate) fn given(value: &Data) -> bool {
    match value {
        Data::None => false,
        Data::Str(text) => !text.is_empty(),
        Data::Dict(pairs) => !pairs.is_empty(),
        _ => true,
    }
}

/// A flag: set only when it is `true`.
pub(crate) fn flag(value: Option<&Data>) -> bool {
    matches!(value, Some(Data::Bool(true)))
}

/// The text of a value: text as it is, nothing for `null`, a number's digits, `true`/`false`, a
/// date or a date and time in ISO 8601, and any other value as its JSON (or nothing when JSON
/// cannot hold it).
pub(crate) fn data_text(value: &Data) -> String {
    match value {
        Data::Str(text) => text.clone(),
        Data::None => String::new(),
        Data::Bool(flag) => flag.to_string(),
        Data::Int(number) => number.to_string(),
        Data::Date(date) => date.isoformat(),
        Data::DateTime(datetime) => datetime.isoformat_with('T'),
        other => super::reply_json(other).map(|json| json.to_string()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_is_anything_but_null_empty_text_or_an_empty_mapping() {
        assert!(!given(&Data::None));
        assert!(!given(&Data::Str(String::new())));
        assert!(!given(&Data::Dict(Vec::new())));
        assert!(given(&Data::Str("k".into())));
        assert!(given(&Data::Int(0)));
        assert!(given(&Data::Bool(false)));
        assert!(given(&Data::List(Vec::new())));
    }

    #[test]
    fn text_of_settings_values() {
        assert_eq!(data_text(&Data::Str("a".into())), "a");
        assert_eq!(data_text(&Data::None), "");
        assert_eq!(data_text(&Data::Int(7)), "7");
        assert_eq!(data_text(&Data::Bool(true)), "true");
        assert_eq!(data_text(&Data::List(vec![Data::Int(1)])), "[1]");
        assert!(flag(Some(&Data::Bool(true))));
        assert!(!flag(Some(&Data::Int(1))));
        assert!(!flag(None));
    }
}
