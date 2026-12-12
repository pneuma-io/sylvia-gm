//! `${VAR}` in settings text becomes the environment variable's value; `$${` is a literal `${`.

use super::env::Environment;
use super::ConfigFailure;
use sylvia_base::yaml::Data;

/// `value` with every text in it resolved. `source` names where it came from, extended as
/// `.key` and `[index]` on the way down, for the message when a variable is not set.
pub fn resolve_vars(value: &Data, source: &str, env: &Environment) -> Result<Data, ConfigFailure> {
    Ok(match value {
        Data::Str(text) => Data::Str(resolve_string(text, source, env)?),
        Data::Dict(pairs) => Data::Dict(
            pairs
                .iter()
                .map(|(key, item)| {
                    Ok((
                        key.clone(),
                        resolve_vars(item, &format!("{source}.{}", super::typed::data_text(key)), env)?,
                    ))
                })
                .collect::<Result<_, ConfigFailure>>()?,
        ),
        Data::List(items) => Data::List(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| resolve_vars(item, &format!("{source}[{index}]"), env))
                .collect::<Result<_, _>>()?,
        ),
        other => other.clone(),
    })
}

/// `value` with each `${NAME}` (`NAME` a letter or `_`, then letters, digits and `_`) replaced
/// by that variable, and each `$${` by `${`.
pub(crate) fn resolve_string(value: &str, source: &str, env: &Environment) -> Result<String, ConfigFailure> {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(dollar) = rest.find('$') {
        out.push_str(&rest[..dollar]);
        rest = &rest[dollar..];
        if let Some(after) = rest.strip_prefix("$${") {
            out.push_str("${");
            rest = after;
        } else if let Some((name, after)) = reference(rest) {
            match env.get(name) {
                Some(value) => out.push_str(value?),
                None => {
                    return Err(ConfigFailure::config(format!(
                        "Environment variable '{name}' referenced in {source} but not set. Set it in .env or your shell environment."
                    )))
                }
            }
            rest = after;
        } else {
            out.push('$');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// The name in a `${NAME}` at the start of `text`, and the text after it.
fn reference(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix("${")?;
    let end = inner.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    let name = &inner[..end];
    let starts_well = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    (starts_well && inner[end..].starts_with('}')).then(|| (name, &inner[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(text: &str) -> Result<String, ConfigFailure> {
        resolve_string(text, "config", &Environment::of(&[("A", "x"), ("_B1", "y$${A}")]))
    }

    #[test]
    fn references_and_escapes() {
        for (text, expected) in [
            ("${A}", "x"),
            ("a${A}b${_B1}c", "axby$${A}c"),
            ("$${A}", "${A}"),
            ("$$${A}", "$${A}"),
            ("$$$${A}", "$$${A}"),
            ("$${${A}", "${x"),
            ("${A", "${A"),
            ("${}", "${}"),
            ("${1A}", "${1A}"),
            ("${A-}", "${A-}"),
            ("$ {A} $", "$ {A} $"),
            ("\u{e9}${A}\u{e9}", "\u{e9}x\u{e9}"),
        ] {
            assert_eq!(resolved(text).unwrap(), expected, "{text}");
        }
    }

    #[test]
    fn an_unset_variable_names_its_place() {
        let error = resolved("${MISSING}").unwrap_err();
        assert!(error
            .to_string()
            .starts_with("Environment variable 'MISSING' referenced in config but not set."));
    }
}
