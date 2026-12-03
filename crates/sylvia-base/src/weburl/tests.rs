//! The hostile-URL table for remote asset references: `ok`, `unreadable`, or `credentials`
//! (no host, or user information present).

use super::*;

fn outcome(uri: &str) -> &'static str {
    match http_asset_reference(uri) {
        Ok(()) => "ok",
        Err(AssetRefusal::Unreadable(_)) => "unreadable",
        Err(AssetRefusal::HostOrCredentials) => "credentials",
    }
}

#[test]
fn remote_asset_references() {
    let table: &[(&str, &str)] = &[
        ("https://example.com/a.png", "ok"),
        ("http://example.com", "ok"),
        ("https://example.com:8443/a.png?size=2#top", "ok"),
        ("https://127.0.0.1/a.png", "ok"),
        ("https://[::1]/a.png", "ok"),
        ("https://EXAMPLE.com/a.png", "ok"),
        // User information.
        ("https://user@example.com/a.png", "credentials"),
        ("https://user:pw@example.com/a.png", "credentials"),
        ("https://:pw@example.com/a.png", "credentials"),
        ("https://a@b@example.com/a.png", "credentials"),
        ("https://@example.com/a.png", "ok"),
        ("https://:@example.com/a.png", "ok"),
        // Tightened: a browser ends the host at the backslash (`evil.example`).
        ("https://evil.example\\@example.com/a.png", "unreadable"),
        // No host.
        ("https:///a.png", "credentials"),
        ("https://", "credentials"),
        ("https://:8443/a.png", "credentials"),
        // Hosts that do not read as one.
        ("https://[::1/a.png", "unreadable"),
        ("https://[example.com]/a.png", "unreadable"),
        ("https://[v1./a.png", "unreadable"),
        ("https://[v1.]/a.png", "unreadable"),
        ("https://[vz.x]/a.png", "unreadable"),
        // Saved references the parser refuses but the written form reads: a port out of range or
        // not a number, and an IPvFuture host.
        ("https://example.com:99999/a.png", "ok"),
        ("https://example.com:port/a.png", "ok"),
        ("http://[v1.x]/a.png", "ok"),
        ("http://[v1f.x:y]:8080/a.png", "ok"),
        // Tightened (was `ok`): a space.
        ("https://exa mple.com/a.png", "unreadable"),
        ("https://ex%61mple.com/a.png", "ok"),
        ("https://\u{043f}\u{0440}\u{0438}\u{043c}\u{0435}\u{0440}.\u{0440}\u{0444}/a.png", "ok"),
        // Delimiters inside the reference.
        ("https://example.com#@evil.example/a.png", "ok"),
        ("https://example.com?@evil.example/a.png", "ok"),
        ("https://example.com/a.png@evil.example", "ok"),
        // Unsafe characters anywhere (the callers refuse whitespace before this check).
        ("https://example.com/a\\b.png", "unreadable"),
        ("https://example.com/a\u{1}b.png", "unreadable"),
        ("https://example.com/a\u{7f}b.png", "unreadable"),
    ];
    let wrong: Vec<String> = table
        .iter()
        .filter(|(uri, expected)| outcome(uri) != *expected)
        .map(|(uri, expected)| format!("{uri:?}: expected {expected}, got {}", outcome(uri)))
        .collect();
    assert!(wrong.is_empty(), "{} rows differ:\n{}", wrong.len(), wrong.join("\n"));
}
