//! The hostile-URL table for the updater's location checks.
//!
//! Each row is an input and the outcome the check must give: `ok`, or the refusal it reports.
//! The refusals are named by code and message:
//!
//! | name | code | message |
//! | --- | --- | --- |
//! | `official` | `untrusted_origin` | The update does not use an official release location. |
//! | `invalid` | `untrusted_origin` | The update location is invalid. |
//! | `requests` | `untrusted_origin` | Only official Sylvia release requests are allowed. |
//! | `distribution` | `wrong_distribution` | The update artifact does not match this distribution. |
//! | `redirect` | `unsafe_redirect` | The update service returned an unsafe redirect. |
//! | `final` | `unsafe_redirect` | The final update location is not trusted. |
//! | `failed` | `update_failed` | The update operation failed. ... |

use super::*;

const VERSION: &str = "0.4.2";
const RELEASE: &str = "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/";
const ASSET: &str = "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/sylvia-gm-0.4.2-windows-x86_64-setup.exe";
const ASSETS_HOST: &str = "https://release-assets.githubusercontent.com";

fn name(result: CodedResult<()>) -> &'static str {
    let Err(error) = result else { return "ok" };
    match (error.code.as_str(), error.message.as_str()) {
        ("untrusted_origin", "The update does not use an official release location.") => "official",
        ("untrusted_origin", "The update location is invalid.") => "invalid",
        ("untrusted_origin", "Only official Sylvia release requests are allowed.") => "requests",
        ("wrong_distribution", _) => "distribution",
        ("unsafe_redirect", "The update service returned an unsafe redirect.") => "redirect",
        ("unsafe_redirect", "The final update location is not trusted.") => "final",
        ("update_failed", _) => "failed",
        other => panic!("unexpected refusal {other:?}"),
    }
}

fn check(rows: &[(String, &str)], run: impl Fn(&str) -> CodedResult<()>, what: &str) {
    let mut wrong = Vec::new();
    for (input, expected) in rows {
        let got = name(run(input));
        if got != *expected {
            wrong.push(format!("{what} {input:?}: expected {expected}, got {got}"));
        }
    }
    assert!(wrong.is_empty(), "{} rows differ:\n{}", wrong.len(), wrong.join("\n"));
}

fn rows(table: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
    table
        .iter()
        .map(|(input, expected)| {
            let input = input
                .replace("{RELEASE}", RELEASE)
                .replace("{ASSET}", ASSET)
                .replace("{ASSETS}", ASSETS_HOST);
            (input, *expected)
        })
        .collect()
}

/// A URL that names the official release but is exactly `length` characters long.
fn long_asset(length: usize) -> String {
    let stem = format!("{RELEASE}x");
    let suffix = "-setup.exe";
    format!("{stem}{}{suffix}", "a".repeat(length - stem.len() - suffix.len()))
}

#[test]
fn release_locations() {
    let mut table = rows(&[
        // The official location, and what it may vary in.
        ("{ASSET}", "ok"),
        ("{RELEASE}X-SETUP.EXE", "ok"),
        ("{RELEASE}a%C3%A9-setup.exe", "ok"),
        ("{RELEASE}a%41-setup.exe", "ok"),
        ("{RELEASE}a-setup.exe", "ok"),
        // Scheme.
        // Tightened (was ok): only the exact form is accepted.
        ("HTTPS://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("http://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("ftp://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("//github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https:github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https:/github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https:///github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        // User information.
        (
            "https://github.com@evil.example/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe",
            "official",
        ),
        (
            "https://evil.example@github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe",
            "official",
        ),
        ("https://user:pass@github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://@github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://:@github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        // Look-alike and altered hosts.
        (
            "https://github.com.evil.example/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe",
            "official",
        ),
        ("https://evilgithub.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github.com./pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://GITHUB.COM/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://GitHub.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://g\u{0456}thub.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://xn--gthub-n4a.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github\u{3002}com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://git%68ub.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://140.82.112.3/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://[::1]/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://[github.com]/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "invalid"),
        ("https://[::1/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "invalid"),
        ("https:///pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        // Ports.
        ("https://github.com:443/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github.com:444/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github.com:/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github.com:0443/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        // Paths that leave the release, as written and encoded.
        ("{RELEASE}../v0.4.1/x-setup.exe", "official"),
        ("{RELEASE}%2e%2e/v0.4.1/x-setup.exe", "official"),
        ("{RELEASE}%2E%2E/v0.4.1/x-setup.exe", "official"),
        ("{RELEASE}.%2e/x-setup.exe", "official"),
        ("{RELEASE}..", "official"),
        ("{RELEASE}%2e%2e", "official"),
        ("{RELEASE}.", "official"),
        ("{RELEASE}%2e", "official"),
        ("{RELEASE}", "official"),
        ("{RELEASE}a%2fb-setup.exe", "official"),
        ("{RELEASE}a%2Fb-setup.exe", "official"),
        ("{RELEASE}a/b-setup.exe", "official"),
        ("{RELEASE}/x-setup.exe", "official"),
        ("https://github.com//pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/./x-setup.exe", "official"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.1/x-setup.exe", "official"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2x/x-setup.exe", "official"),
        ("https://github.com/Pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github.com/evil/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2", "official"),
        // Backslashes, raw and encoded.
        ("{RELEASE}a\\b-setup.exe", "official"),
        (
            "https://github.com\\@evil.example/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe",
            "official",
        ),
        ("{RELEASE}a%5cb-setup.exe", "official"),
        ("{RELEASE}a%5Cb-setup.exe", "official"),
        // Whitespace and control characters, raw and encoded.
        ("{RELEASE}a\tb-setup.exe", "official"),
        ("{RELEASE}a\rb-setup.exe", "official"),
        ("{RELEASE}a\nb-setup.exe", "official"),
        ("{RELEASE}a b-setup.exe", "official"),
        (" {ASSET}", "official"),
        ("{ASSET} ", "official"),
        ("\t{ASSET}", "official"),
        ("{ASSET}\n", "official"),
        ("https://git\thub.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x-setup.exe", "official"),
        ("{RELEASE}a\u{0}b-setup.exe", "official"),
        ("{RELEASE}a%09b-setup.exe", "official"),
        ("{RELEASE}a%0ab-setup.exe", "official"),
        ("{RELEASE}a%0Db-setup.exe", "official"),
        ("{RELEASE}a%00b-setup.exe", "official"),
        ("{RELEASE}a%20b-setup.exe", "ok"),
        // Other characters the official location never has. Tightened (was ok): DEL, and
        // characters the parser would percent-encode.
        ("{RELEASE}x\u{7f}-setup.exe", "official"),
        ("{RELEASE}x\u{e9}-setup.exe", "official"),
        ("{RELEASE}x\u{202e}-setup.exe", "official"),
        // Query and fragment.
        ("{ASSET}?x=1", "official"),
        ("{ASSET}#top", "official"),
        // Tightened (was ok): an empty query or fragment.
        ("{ASSET}?", "official"),
        ("{ASSET}#", "official"),
        ("{ASSET}?#", "official"),
        // Percent signs that are not escapes, and escapes that are not UTF-8.
        ("{RELEASE}x%zz-setup.exe", "official"),
        ("{RELEASE}x%-setup.exe", "official"),
        ("{RELEASE}x%2-setup.exe", "official"),
        ("{RELEASE}x%ff-setup.exe", "invalid"),
        ("{RELEASE}x%c3-setup.exe", "invalid"),
        ("{RELEASE}x%ed%a0%80-setup.exe", "invalid"),
    ]);
    table.push((long_asset(2048), "ok"));
    table.push((long_asset(2049), "official"));
    check(
        &table,
        |input| release_url(&Json::String(input.into()), VERSION, Some("installed")).map(|_| ()),
        "release_url",
    );

    // The distribution must match, and only a text value is a location.
    assert_eq!(
        name(release_url(&Json::String(ASSET.into()), VERSION, Some("portable")).map(|_| ())),
        "distribution"
    );
    assert_eq!(name(release_url(&Json::String(ASSET.into()), VERSION, None).map(|_| ())), "ok");
    let portable = format!("{RELEASE}x-Portable.Zip");
    assert_eq!(name(release_url(&Json::String(portable), VERSION, Some("portable")).map(|_| ())), "ok");
    for value in [Json::Null, Json::Bool(true), serde_json::json!(1), serde_json::json!([ASSET])] {
        assert_eq!(name(release_url(&value, VERSION, None).map(|_| ())), "official");
    }
}

#[test]
fn official_requests() {
    let table = rows(&[
        (OFFICIAL_RELEASES, "ok"),
        ("{ASSET}", "ok"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.1/x", "ok"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/anything/x%41", "ok"),
        // Tightened (was ok): only the exact form is accepted.
        ("HTTPS://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        // The index only exactly.
        ("https://api.github.com/repos/pneuma-io/sylvia-gm/releases?per_page=31", "requests"),
        ("https://api.github.com/repos/pneuma-io/sylvia-gm/releases?per_page=30#", "requests"),
        ("https://api.github.com/repos/pneuma-io/sylvia-gm/releases", "requests"),
        ("https://API.github.com/repos/pneuma-io/sylvia-gm/releases?per_page=30", "requests"),
        // Exactly one asset of one release.
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x/y", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x%2fy", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/../x", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/%2e%2e/x", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/..", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/%2E", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download//x", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v1/../../../../evil/repo/x", "requests"),
        ("https://github.com/evil/repo/releases/download/v0.4.2/x", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x?y", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x#y", "requests"),
        // Tightened (was ok): an empty query or fragment.
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x?", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x#", "requests"),
        // Hosts, user information and ports.
        ("https://evil.example/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        ("https://github.com@evil.example/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        ("https://x@github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        ("https://github.com:443/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        ("https://github.com:444/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        ("https://github.com./pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        ("https://GITHUB.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        (
            "https://release-assets.githubusercontent.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x",
            "requests",
        ),
        ("http://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "requests"),
        ("https://[::1/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "invalid"),
        // Characters.
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a\\b", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a%5cb", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a\tb", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a b", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a%0ab", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a%zz", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a%ff", "invalid"),
        // Tightened (was ok): DEL, and characters the parser would percent-encode.
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/a\u{7f}", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/\u{e9}", "requests"),
    ]);
    check(&table, official_request, "official_request");
}

#[test]
fn redirects() {
    let table = rows(&[
        ("{ASSETS}/github-production-release-asset/1/2?sp=r&sv=2018-11-09&sig=abc%3D&jwt=a.b.c", "ok"),
        ("{ASSETS}/x", "ok"),
        // Tightened (was ok): the parser would add the path's "/".
        ("{ASSETS}", "redirect"),
        ("{ASSET}", "ok"),
        // An allow-listed host followed by a path that is not an official request.
        ("https://github.com/evil/repo/releases/download/v1/x", "requests"),
        ("https://github.com/", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x/y", "requests"),
        // Changed refusal (was requests): the parser would resolve the dot segment.
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/%2e%2e", "redirect"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x?token=1", "requests"),
        ("https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/x%ff", "invalid"),
        // Hosts that are not allow-listed, or only look allow-listed.
        ("https://objects.githubusercontent.com/x", "redirect"),
        ("https://release-assets.githubusercontent.com.evil.example/x", "redirect"),
        ("https://evil.example/?https://release-assets.githubusercontent.com/x", "redirect"),
        ("https://evil.example/#@release-assets.githubusercontent.com/x", "redirect"),
        ("https://release-assets.githubusercontent.com@evil.example/x", "redirect"),
        ("https://x@release-assets.githubusercontent.com/x", "redirect"),
        ("https://Release-Assets.githubusercontent.com/x", "redirect"),
        ("https://release-assets.githubusercontent.com./x", "redirect"),
        ("https://release-assets.githubusercontent.com:443/x", "redirect"),
        ("https://release-assets.githubusercontent.com:8443/x", "redirect"),
        ("https://release-assets%2egithubusercontent.com/x", "redirect"),
        ("https://api.github.com/repos/pneuma-io/sylvia-gm/releases?per_page=30", "redirect"),
        ("https://[::1]/x", "redirect"),
        ("https://[::1/x", "redirect"),
        ("https://127.0.0.1/x", "redirect"),
        ("http://release-assets.githubusercontent.com/x", "redirect"),
        ("ftp://release-assets.githubusercontent.com/x", "redirect"),
        ("/pneuma-io/sylvia-gm/releases/download/v0.4.2/x", "redirect"),
        ("//release-assets.githubusercontent.com/x", "redirect"),
        // Fragments and characters.
        ("{ASSETS}/x#y", "redirect"),
        // Tightened (was ok): an empty fragment.
        ("{ASSETS}/x#", "redirect"),
        ("{ASSETS}/a\\b", "redirect"),
        ("{ASSETS}/a b", "redirect"),
        ("{ASSETS}/a\tb", "redirect"),
        ("{ASSETS}/a\nb", "redirect"),
        ("{ASSETS}/x?a=\u{1}", "redirect"),
        // Tightened (was ok): only the exact form is requested, so nothing the parser would
        // rewrite (case, dot segments, percent-encoding) is followed.
        ("HTTPS://release-assets.githubusercontent.com/x", "redirect"),
        ("{ASSETS}/a/../b", "redirect"),
        ("{ASSETS}/%2e%2e/b", "redirect"),
        ("{ASSETS}/\u{e9}", "redirect"),
        ("{ASSETS}/x?a='b'", "redirect"),
    ]);
    check(&table, check_redirect, "check_redirect");
}

#[test]
fn final_locations() {
    let table = rows(&[
        ("https://api.github.com/repos/pneuma-io/sylvia-gm/releases?per_page=30", "ok"),
        ("{ASSET}", "ok"),
        ("{ASSETS}/x?sig=1", "ok"),
        ("http://api.github.com/repos", "final"),
        ("https://api.github.com:443/repos", "final"),
        ("https://x@api.github.com/repos", "final"),
        ("https://evil.example/", "final"),
        ("https://API.GITHUB.COM/", "final"),
        ("https://api.github.com.evil.example/", "final"),
        ("https://[::1/", "failed"),
    ]);
    check(&table, check_final_location, "check_final_location");
}
