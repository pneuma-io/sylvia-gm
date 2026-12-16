//! A runtime's own error text, made fit for an audit: no sign-in material, nothing private, on
//! one line and short. The ChatGPT and Claude providers keep what their runtimes say about a
//! failure this way; the player never reads it.

/// The longest runtime error text kept, in characters.
pub const RUNTIME_TEXT_LIMIT: usize = 300;

/// Words that mark a token as a credential, or the next token as one's value.
const SECRET_WORDS: [&str; 11] = [
    "secret",
    "token",
    "password",
    "passwd",
    "bearer",
    "apikey",
    "api_key",
    "api-key",
    "cookie",
    "credential",
    "authorization",
];

/// A runtime's error text as the audit may keep it: on one line, at most
/// [`RUNTIME_TEXT_LIMIT`] characters, with anything that may be sign-in material or private
/// replaced. That is each email address; each URL's user, query and fragment; each token that
/// names a credential (`secret`, `token`, `bearer`, ...) and the value after such a name; each
/// JSON Web Token; and each long run of letters and digits (a key, an id).
pub fn scrub(text: &str) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let mut out = String::new();
    let mut redact_next = false;
    let mut token = String::new();
    // A trailing separator ends the last token.
    for c in flat.chars().chain([' ']) {
        if c.is_whitespace()
            || matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';')
        {
            if !token.is_empty() {
                let (scrubbed, names_value) = scrub_token(&token, redact_next);
                redact_next = names_value;
                out.push_str(&scrubbed);
                token.clear();
            }
            out.push(c);
        } else {
            token.push(c);
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > RUNTIME_TEXT_LIMIT {
        let mut cut: String = collapsed.chars().take(RUNTIME_TEXT_LIMIT - 1).collect();
        cut.push('…');
        return cut;
    }
    collapsed
}

/// Whether `run` looks like a key or an id: 20 or more letters and digits, both present.
fn key_like(run: &str) -> bool {
    run.len() >= 20
        && run.chars().any(|c| c.is_ascii_digit())
        && run.chars().any(|c| c.is_ascii_alphabetic())
        && run.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+/=~%".contains(c))
}

/// One token scrubbed, and whether the token after it is a credential's value.
fn scrub_token(token: &str, is_value: bool) -> (String, bool) {
    const REDACTED: &str = "<redacted>";
    if is_value {
        return (REDACTED.into(), false);
    }
    if let Some(scheme_end) = token.find("://") {
        // The scheme, host and path; a key-like path segment is replaced too.
        let rest = &token[scheme_end + 3..];
        let cut = rest.find(['?', '#']).unwrap_or(rest.len());
        let (address, extra) = rest.split_at(cut);
        let address = address.rsplit_once('@').map_or(address, |(_, host)| host);
        let path: Vec<&str> = address
            .split('/')
            .map(|segment| if segment.starts_with("eyJ") || key_like(segment) { REDACTED } else { segment })
            .collect();
        let mut url = format!("{}{}", &token[..scheme_end + 3], path.join("/"));
        if !extra.is_empty() {
            url.push('?');
            url.push_str(REDACTED);
        }
        return (url, false);
    }
    let lower = token.to_lowercase();
    if SECRET_WORDS.iter().any(|word| lower.contains(word)) {
        // `Bearer x`, `token: x`, `api_key= x`: the next token is the value.
        let names_value = matches!(lower.as_str(), "bearer" | "basic" | "token")
            || lower.ends_with(':')
            || lower.ends_with('=');
        return (REDACTED.into(), names_value);
    }
    if let Some((user, domain)) = token.split_once('@') {
        if !user.is_empty() && domain.contains('.') {
            return ("<email>".into(), false);
        }
    }
    if token.starts_with("eyJ") || key_like(token) {
        return (REDACTED.into(), false);
    }
    (token.to_owned(), false)
}
