//! Identifiers: names that may stand alone in an expression or a key.

/// A first character with `XID_Start`, or `_`, then `XID_Continue` characters (the
/// `unicode-ident` crate), each tested as written, without normalizing.
pub fn isidentifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| first == '_' || unicode_ident::is_xid_start(first))
        && chars.all(unicode_ident::is_xid_continue)
}
