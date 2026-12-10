//! robots.txt (RFC 9309) for Builder's research fetches: the groups for Builder's product
//! token, else the `*` group; `*` and `$` in paths; the longest matching rule wins, and `Allow`
//! wins a tie.

/// One robots.txt group: its user agents (lower case) and its `(allow, pattern)` rules.
#[derive(Default)]
struct Group {
    agents: Vec<String>,
    rules: Vec<(bool, String)>,
}

/// The rules that apply to one user agent on one host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Robots {
    /// Whether each rule allows, and its path pattern.
    rules: Vec<(bool, String)>,
}

impl Robots {
    /// Everything allowed: a missing robots.txt, or one the host refused to serve (4xx).
    pub fn allow_all() -> Self {
        Self::default()
    }

    /// Nothing allowed: robots.txt was unreachable (5xx), which RFC 9309 reads as a full
    /// disallow until it can be read.
    pub fn disallow_all() -> Self {
        Self { rules: vec![(false, "/".into())] }
    }

    /// The rules in `text` for `product` (Builder's product token, matched case-insensitively).
    pub fn parse(text: &str, product: &str) -> Self {
        let product = product.to_ascii_lowercase();
        // Each group: its user agents and its rules. Consecutive user-agent lines share a group.
        let mut groups: Vec<Group> = Vec::new();
        let mut collecting_agents = false;
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or_default().trim();
            let Some((key, value)) = line.split_once(':') else { continue };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            match key.as_str() {
                "user-agent" => {
                    if !collecting_agents {
                        groups.push(Group::default());
                    }
                    collecting_agents = true;
                    if let Some(group) = groups.last_mut() {
                        group.agents.push(value.to_ascii_lowercase());
                    }
                }
                "allow" | "disallow" => {
                    collecting_agents = false;
                    if value.is_empty() {
                        continue;
                    }
                    if let Some(group) = groups.last_mut() {
                        group.rules.push((key == "allow", value.to_owned()));
                    }
                }
                _ => {}
            }
        }
        let names_builder = |group: &&Group| {
            group.agents.iter().any(|agent| agent != "*" && product.starts_with(agent.as_str()))
        };
        let is_star = |group: &&Group| group.agents.iter().any(|agent| agent == "*");
        let chosen: Vec<&Group> = if groups.iter().any(|group| names_builder(&group)) {
            groups.iter().filter(names_builder).collect()
        } else {
            groups.iter().filter(is_star).collect()
        };
        let rules = chosen.into_iter().flat_map(|group| group.rules.iter().cloned()).collect();
        Self { rules }
    }

    /// Whether `path` (the URL's path and query) may be fetched.
    pub fn allows(&self, path: &str) -> bool {
        if path == "/robots.txt" {
            return true;
        }
        let mut best: Option<(usize, bool)> = None;
        for (allow, pattern) in &self.rules {
            if matches(pattern, path) {
                let length = pattern.len();
                best = match best {
                    Some((found, found_allow)) if found > length || (found == length && found_allow) => {
                        Some((found, found_allow))
                    }
                    _ => Some((length, *allow)),
                };
            }
        }
        best.is_none_or(|(_, allow)| allow)
    }
}

/// Whether a robots.txt path pattern matches from the start of `path`: `*` is any run of
/// characters and a final `$` anchors the end.
fn matches(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix('$') {
        Some(rest) => (rest, true),
        None => (pattern, false),
    };
    let parts: Vec<&str> = pattern.split('*').collect();
    let Some(first) = parts.first() else { return true };
    if !path.starts_with(first) {
        return false;
    }
    let mut at = first.len();
    for (index, part) in parts.iter().enumerate().skip(1) {
        let last = index == parts.len() - 1;
        if last && anchored {
            return path.len() >= at + part.len() && path.ends_with(part);
        }
        match path[at..].find(part) {
            Some(found) => at += found + part.len(),
            None => return false,
        }
    }
    !anchored || at == path.len() || (parts.len() > 1 && parts.last() == Some(&""))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# comment\n\
        User-agent: *\n\
        Disallow: /w/\n\
        Allow: /w/api.php?action=mobileview&\n\
        Disallow: /private\n\
        Disallow: /*.pdf$\n\
        \n\
        User-agent: OtherBot\n\
        Disallow: /\n";

    #[test]
    fn the_star_group_applies_when_no_group_names_builder() {
        let robots = Robots::parse(TEXT, "SylviaGMBuilder");
        assert!(robots.allows("/wiki/Main_Page"));
        assert!(!robots.allows("/w/index.php?title=X"));
        assert!(!robots.allows("/w/api.php?action=parse"));
        assert!(robots.allows("/w/api.php?action=mobileview&page=X"));
        assert!(!robots.allows("/private/thing"));
        assert!(!robots.allows("/files/lore.pdf"));
        assert!(robots.allows("/files/lore.pdf?x=1"));
        assert!(robots.allows("/robots.txt"));
    }

    #[test]
    fn a_group_naming_builder_replaces_the_star_group() {
        let robots = Robots::parse(
            "User-agent: *\nDisallow: /\n\nUser-agent: sylviagmbuilder\nUser-agent: Another\nAllow: /\nDisallow: /secret\n",
            "SylviaGMBuilder",
        );
        assert!(robots.allows("/wiki/Page"));
        assert!(!robots.allows("/secret/page"));
    }

    #[test]
    fn empty_and_unreachable_files() {
        assert!(Robots::parse("", "SylviaGMBuilder").allows("/anything"));
        assert!(Robots::allow_all().allows("/anything"));
        assert!(!Robots::disallow_all().allows("/anything"));
        assert!(Robots::parse("User-agent: *\nDisallow:\n", "SylviaGMBuilder").allows("/x"));
    }

    #[test]
    fn patterns() {
        assert!(matches("/a*b", "/axxb/c"));
        assert!(matches("/a*b$", "/axxb"));
        assert!(!matches("/a*b$", "/axxbc"));
        assert!(matches("/*", "/anything"));
        assert!(matches("/exact$", "/exact"));
        assert!(!matches("/exact$", "/exactly"));
    }
}
