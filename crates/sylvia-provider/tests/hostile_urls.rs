//! The hostile-URL tables for the provider's URL checks (`sylvia_provider::endpoints`): each
//! row is an input and what the check must give for it.

use sylvia_provider::endpoints::{
    audit_endpoint, chatgpt_sign_in_link, endpoint, loopback_preset, plain_base_url, BaseUrlRefusal,
};
use sylvia_provider::routes::inference_base_url;

fn report(what: &str, wrong: Vec<String>) {
    assert!(wrong.is_empty(), "{what}: {} rows differ:\n{}", wrong.len(), wrong.join("\n"));
}

fn table<T, R>(what: &str, rows: &[(&str, T)], run: impl Fn(&str) -> R)
where
    T: PartialEq<R> + std::fmt::Debug,
    R: std::fmt::Debug,
{
    let wrong = rows
        .iter()
        .filter_map(|(input, expected)| {
            let got = run(input);
            (*expected != got).then(|| format!("{input:?}: expected {expected:?}, got {got:?}"))
        })
        .collect();
    report(what, wrong);
}

const AUTHORIZE: &str = "/oauth/authorize?response_type=code&client_id=app_x&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&state=abc";

#[test]
fn chatgpt_sign_in_links() {
    let link = |base: &str| format!("{base}{AUTHORIZE}");
    let rows: Vec<(String, bool)> = vec![
        (link("https://auth.openai.com"), true),
        (link("https://auth.chatgpt.com"), true),
        ("https://auth.openai.com".into(), true),
        ("https://auth.openai.com#@evil.example".into(), true),
        // Scheme and host as written.
        (link("HTTPS://auth.openai.com"), true),
        (link("https://AUTH.OPENAI.COM"), true),
        (link("http://auth.openai.com"), false),
        (link("javascript://auth.openai.com"), false),
        ("javascript:alert(1)//auth.openai.com".into(), false),
        (link("https://auth.openai.com.evil.example"), false),
        (link("https://evil.example/auth.openai.com"), false),
        (link("https://auth.openai.com."), false),
        (link("https://auth%2eopenai.com"), false),
        (link("https://\u{0430}uth.openai.com"), false),
        (link("https://xn--uth-openai-q2a.com"), false),
        (link("https://openai.com"), false),
        (link("https://[::1]"), false),
        (link("https://[::1"), false),
        (link("https://"), false),
        // User information.
        (link("https://auth.openai.com@evil.example"), false),
        (link("https://user@auth.openai.com"), false),
        (link("https://user:pw@auth.openai.com"), false),
        (link("https://:pw@auth.openai.com"), false),
        // Tightened (was true): any user information, even empty.
        (link("https://@auth.openai.com"), false),
        (link("https://:@auth.openai.com"), false),
        (link("https://auth.openai.com\\@evil.example"), false),
        (link("https://evil.example\\@auth.openai.com"), false),
        // Ports.
        (link("https://auth.openai.com:443"), true),
        // Tightened (was true): only 443 itself as written.
        (link("https://auth.openai.com:0443"), false),
        (link("https://auth.openai.com:444"), false),
        (link("https://auth.openai.com:80"), false),
        (link("https://auth.openai.com:abc"), false),
        (link("https://auth.openai.com:"), true),
        // Whitespace and control characters.
        // Tightened (was true): Python removed or stripped these before reading the link.
        (link(" https://auth.openai.com"), false),
        (link("https://auth.openai.com\t"), false),
        (link("https://auth.open\tai.com"), false),
        (link("https://auth.openai.com\n"), false),
        (format!("https://auth.openai.com{AUTHORIZE}\r\n"), false),
        (link("https://auth.openai.com\u{0}"), false),
    ];
    let rows: Vec<(&str, bool)> = rows.iter().map(|(url, ok)| (url.as_str(), *ok)).collect();
    table("sign-in links", &rows, chatgpt_sign_in_link);
}

/// `host path secure`, `host path port-error`, or `error`.
fn facts(url: &str) -> String {
    match endpoint(url) {
        Err(_) => "error".into(),
        Ok(endpoint) => {
            let secure = match endpoint.secure() {
                Ok(true) => "secure",
                Ok(false) => "plain",
                Err(_) => "port-error",
            };
            let path = endpoint.path.as_deref().map_or("-".to_owned(), |path| format!("{path:?}"));
            format!("{} {path} {secure}", endpoint.host.as_deref().unwrap_or("-"))
        }
    }
}

#[test]
fn endpoint_facts() {
    let rows: &[(&str, &str)] = &[
        ("https://api.openai.com/v1", "api.openai.com \"/v1\" secure"),
        ("https://api.openai.com/v1/", "api.openai.com \"/v1/\" secure"),
        ("https://api.deepseek.com", "api.deepseek.com \"\" secure"),
        ("https://api.groq.com/openai/v1", "api.groq.com \"/openai/v1\" secure"),
        ("https://opencode.ai/zen/go/v1", "opencode.ai \"/zen/go/v1\" secure"),
        ("http://localhost:1234/v1", "localhost \"/v1\" plain"),
        // Scheme, host and port.
        ("HTTPS://api.openai.com/v1", "api.openai.com \"/v1\" secure"),
        ("https://API.OPENAI.COM/v1", "api.openai.com \"/v1\" secure"),
        ("http://api.openai.com/v1", "api.openai.com \"/v1\" plain"),
        ("https://api.openai.com:443/v1", "api.openai.com \"/v1\" secure"),
        ("https://api.openai.com:0443/v1", "api.openai.com \"/v1\" secure"),
        ("https://api.openai.com:444/v1", "api.openai.com \"/v1\" plain"),
        // Changed: a port the parser cannot read gives no host or path. For `https` it is still
        // the error it was.
        ("https://api.openai.com:abc/v1", "- - port-error"),
        ("http://api.openai.com:abc/v1", "- - plain"),
        ("https://api.openai.com:99999/v1", "- - port-error"),
        // Tightened (was the host after "@"): user information means no documented host.
        ("https://user:pw@api.openai.com/v1", "- \"/v1\" secure"),
        ("https://api.openai.com@evil.example/v1", "- \"/v1\" secure"),
        ("https://[::1]x@api.openai.com/v1", "- \"/v1\" secure"),
        ("https://api.openai.com.evil.example/v1", "api.openai.com.evil.example \"/v1\" secure"),
        ("https://api.openai.com./v1", "api.openai.com. \"/v1\" secure"),
        // Changed: a host the parser would rewrite is no host (it matched nothing before either).
        ("https://api%2eopenai.com/v1", "- \"/v1\" secure"),
        ("https://\u{0430}pi.openai.com/v1", "- \"/v1\" secure"),
        // Tightened (was evil.example): a backslash gives no facts at all.
        ("https://api.openai.com\\@evil.example/v1", "- - plain"),
        ("https://[::1]:8443/v1", "::1 \"/v1\" plain"),
        ("https://[::1/v1", "error"),
        // Paths as written.
        // Changed: a path the parser would rewrite is no path (it matched no route before either).
        ("https://api.groq.com/x/../openai/v1", "api.groq.com - secure"),
        ("https://api.groq.com/%6Fpenai/v1", "api.groq.com \"/%6Fpenai/v1\" secure"),
        ("https://api.groq.com//openai/v1", "api.groq.com \"//openai/v1\" secure"),
        ("https://api.groq.com/openai/v1?x=1#y", "api.groq.com \"/openai/v1\" secure"),
        // Not URLs.
        ("", "- - plain"),
        ("not a url", "- - plain"),
        ("api.openai.com/v1", "- - plain"),
    ];
    table("endpoint facts", rows, facts);
}

#[test]
fn loopback_presets() {
    let local = |url: &str| loopback_preset(url).map_err(|_| ());
    let rows: &[(&str, Result<bool, ()>)] = &[
        ("http://127.0.0.1:1234/v1", Ok(true)),
        ("http://localhost:11434/v1", Ok(true)),
        ("http://[::1]:8080/v1", Ok(true)),
        ("http://LOCALHOST:11434/v1", Ok(true)),
        // Tightened (was true): user information.
        ("http://user@127.0.0.1:1234/v1", Ok(false)),
        ("http://127.0.0.2:1234/v1", Ok(false)),
        ("http://127.1:1234/v1", Ok(false)),
        ("http://0x7f.0.0.1:1234/v1", Ok(false)),
        ("http://2130706433:1234/v1", Ok(false)),
        ("http://[0:0::1]:1234/v1", Ok(false)),
        ("http://[::ffff:127.0.0.1]:1234/v1", Ok(false)),
        ("http://localhost.:1234/v1", Ok(false)),
        ("http://localhost.evil.example/v1", Ok(false)),
        ("http://127.0.0.1.nip.io/v1", Ok(false)),
        ("http://127.0.0.1@evil.example/v1", Ok(false)),
        ("http://evil.example/127.0.0.1", Ok(false)),
        ("http://192.168.1.10:1234/v1", Ok(false)),
        ("http://[::1:1234/v1", Err(())),
    ];
    table("loopback presets", rows, local);
}

fn plain(candidate: &str) -> &'static str {
    match plain_base_url(candidate) {
        Ok(()) => "ok",
        Err(BaseUrlRefusal::NotPlain) => "not-plain",
        Err(BaseUrlRefusal::Unreadable(_)) => "unreadable",
    }
}

#[test]
fn saved_base_urls() {
    let rows: &[(&str, &str)] = &[
        ("https://api.example.com/v1", "ok"),
        ("http://localhost:1234/v1", "ok"),
        ("http://127.0.0.1:1234", "ok"),
        ("http://[::1]:8080/v1", "ok"),
        ("HTTPS://API.EXAMPLE.COM/v1", "ok"),
        ("https://api.example.com:443/v1", "ok"),
        // Not HTTP(S), or no host.
        ("ftp://api.example.com/v1", "not-plain"),
        ("file:///etc/passwd", "not-plain"),
        ("javascript:alert(1)", "not-plain"),
        ("api.example.com/v1", "not-plain"),
        ("//api.example.com/v1", "not-plain"),
        ("https:///v1", "not-plain"),
        ("https://", "unreadable"),
        ("https://:8080/v1", "unreadable"),
        // User information.
        ("https://user@api.example.com/v1", "not-plain"),
        ("https://user:pw@api.example.com/v1", "not-plain"),
        ("https://@api.example.com/v1", "not-plain"),
        ("https://:@api.example.com/v1", "not-plain"),
        ("https://api.example.com\\@evil.example/v1", "not-plain"),
        // Query and fragment.
        ("https://api.example.com/v1?key=secret", "not-plain"),
        ("https://api.example.com/v1#frag", "not-plain"),
        // Tightened (was ok): an empty query or fragment.
        ("https://api.example.com/v1?", "not-plain"),
        ("https://api.example.com/v1#", "not-plain"),
        // Hosts and ports that do not read as one.
        ("https://[::1/v1", "unreadable"),
        ("https://[api.example.com]/v1", "unreadable"),
        // Tightened (was ok): ports and hosts the parser cannot read or would rewrite, spaces,
        // backslashes (a browser reads host evil.example), tabs, and non-ASCII host names.
        ("https://api.example.com:abc/v1", "unreadable"),
        ("https://api.example.com:99999/v1", "unreadable"),
        ("https://exa mple.com/v1", "not-plain"),
        ("https://ex%61mple.com/v1", "not-plain"),
        ("https://evil.example\\x.example/v1", "not-plain"),
        ("https://api.example.com\t/v1", "not-plain"),
        ("https://\u{043f}\u{0440}\u{0438}\u{043c}\u{0435}\u{0440}.\u{0440}\u{0444}/v1", "not-plain"),
    ];
    table("saved base URLs", rows, plain);
}

#[test]
fn opencode_routes() {
    let resolve = |input: &str| {
        let (url, protocol) = input.split_once(' ').unwrap();
        inference_base_url(url, protocol).map_err(|_| ())
    };
    let ok = |text: &str| Ok::<String, ()>(text.to_owned());
    let rows: &[(&str, Result<String, ()>)] = &[
        ("https://opencode.ai/zen/v1 chat_completions", ok("https://opencode.ai/inference/openai/v1")),
        (
            "https://opencode.ai/zen/go/v1/ anthropic_messages",
            ok("https://opencode.ai/inference/go/anthropic/v1"),
        ),
        (
            "https://opencode.ai/inference/v1 gemini_generate_content",
            ok("https://opencode.ai/inference/google/v1beta"),
        ),
        ("https://opencode.ai/zen/v1?x=1 responses", ok("https://opencode.ai/inference/openai/v1?x=1")),
        ("https://opencode.ai/zen/v1?#f responses", ok("https://opencode.ai/inference/openai/v1#f")),
        ("HTTPS://opencode.ai/zen/v1 chat_completions", ok("https://opencode.ai/inference/openai/v1")),
        ("https://opencode.ai/zen/v1 codex_app_server", ok("https://opencode.ai/zen/v1")),
        // Anything not exactly the gateway is left as it is.
        ("https://opencode.ai:443/zen/v1 chat_completions", ok("https://opencode.ai:443/zen/v1")),
        ("https://OPENCODE.AI/zen/v1 chat_completions", ok("https://OPENCODE.AI/zen/v1")),
        ("https://x@opencode.ai/zen/v1 chat_completions", ok("https://x@opencode.ai/zen/v1")),
        ("http://opencode.ai/zen/v1 chat_completions", ok("http://opencode.ai/zen/v1")),
        (
            "https://opencode.ai.evil.example/zen/v1 chat_completions",
            ok("https://opencode.ai.evil.example/zen/v1"),
        ),
        (
            "https://opencode.ai/inference/../zen/v1 chat_completions",
            ok("https://opencode.ai/inference/../zen/v1"),
        ),
        (
            "https://opencode.ai/inference/%2e%2e/v1 chat_completions",
            ok("https://opencode.ai/inference/%2e%2e/v1"),
        ),
        ("https://api.example.com/v1 chat_completions", ok("https://api.example.com/v1")),
        ("https://[::1/v1 chat_completions", Err(())),
    ];
    table("OpenCode routes", rows, resolve);
}

#[test]
fn audit_endpoints() {
    let rows: &[(&str, &str)] = &[
        ("https://user:secret@api.example.com:8443/v1?key=secret#secret", "https://api.example.com:8443/v1"),
        ("https://api.example.com/v1", "https://api.example.com/v1"),
        ("https://API.example.com:443/v1", "https://api.example.com:443/v1"),
        ("http://[::1]:1234/v1", "http://[::1]:1234/v1"),
        // Changed: unreadable or unsafe shows nothing.
        ("https://api.example.com:abc/v1", "unavailable"),
        ("https://api.example.com/v1;key=secret", "https://api.example.com/v1;key=secret"),
        ("https://x\\@evil.example/v1", "unavailable"),
        ("https://secret@evil.example", "https://evil.example"),
        ("not a url", "unavailable"),
        ("https://[::1/v1", "unavailable"),
        ("https:///v1", "unavailable"),
    ];
    table("audit endpoints", rows, audit_endpoint);
    // Credentials, queries and fragments never reach a trace.
    for (input, _) in rows {
        if !input.contains(";key=secret") {
            assert!(!audit_endpoint(input).contains("secret"), "{input:?}");
        }
    }
}
