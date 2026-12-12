//! `cargo xtask deps`: the dependencies between workspace crates match `xtask/crate-deps.txt`.
//!
//! The edges come from `cargo metadata`: each workspace crate's dependencies on other workspace
//! crates, as normal, build or dev dependencies (a dev dependency on a crate that is also a normal
//! one only adds test features, so the normal edge covers it). A new edge fails until its line is
//! added to the table, so a layering change is a reviewed edit; a line whose edge is gone fails
//! until it is removed, so the table stays the real graph.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::util::{capture, error, posix, read_text, Result};

const TABLE: &str = "xtask/crate-deps.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Normal,
    Build,
    Dev,
}

/// One workspace crate depending on another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Edge {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) kind: Kind,
}

impl fmt::Display for Edge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} -> {}", self.from, self.to)?;
        match self.kind {
            Kind::Normal => Ok(()),
            Kind::Build => f.write_str(" (build)"),
            Kind::Dev => f.write_str(" (dev)"),
        }
    }
}

/// The workspace's crates, each with its folder relative to the checkout, and their edges.
pub(crate) struct Workspace {
    pub(crate) crates: BTreeMap<String, String>,
    pub(crate) edges: BTreeSet<Edge>,
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if !arguments.is_empty() {
        eprintln!("usage: cargo xtask deps");
        return 2;
    }
    let result = workspace(root).and_then(|workspace| {
        let table = parse_table(&read_text(&root.join(TABLE))?)?;
        Ok(compare(&workspace.edges, &table))
    });
    match result {
        Ok(problems) if problems.is_empty() => {
            println!("deps: every dependency between workspace crates is in {TABLE}");
            0
        }
        Ok(problems) => {
            for problem in problems {
                println!("{problem}");
            }
            1
        }
        Err(problem) => {
            eprintln!("deps: {problem}");
            1
        }
    }
}

pub(crate) fn workspace(root: &Path) -> Result<Workspace> {
    let text = capture(Command::new("cargo").current_dir(root).args([
        "metadata",
        "--format-version",
        "1",
        "--no-deps",
        "--locked",
    ]))?;
    let metadata: Value =
        serde_json::from_str(&text).map_err(|problem| error(format!("cargo metadata: {problem}")))?;
    from_metadata(&metadata)
}

fn from_metadata(metadata: &Value) -> Result<Workspace> {
    let malformed = || error("cargo metadata: unexpected shape");
    let root = Path::new(metadata["workspace_root"].as_str().ok_or_else(malformed)?);
    let packages = metadata["packages"].as_array().ok_or_else(malformed)?;
    let mut crates = BTreeMap::new();
    for package in packages {
        let name = package["name"].as_str().ok_or_else(malformed)?;
        let manifest = PathBuf::from(package["manifest_path"].as_str().ok_or_else(malformed)?);
        let folder = manifest.parent().ok_or_else(malformed)?;
        let relative = folder.strip_prefix(root).unwrap_or(folder);
        crates.insert(name.to_owned(), posix(relative));
    }
    let mut edges = BTreeSet::new();
    for package in packages {
        let from = package["name"].as_str().ok_or_else(malformed)?;
        for dependency in package["dependencies"].as_array().ok_or_else(malformed)? {
            let to = dependency["name"].as_str().ok_or_else(malformed)?;
            if !crates.contains_key(to) {
                continue;
            }
            let kind = match dependency["kind"].as_str() {
                None => Kind::Normal,
                Some("build") => Kind::Build,
                Some("dev") => Kind::Dev,
                Some(other) => return Err(error(format!("cargo metadata: dependency kind {other:?}"))),
            };
            edges.insert(Edge { from: from.to_owned(), to: to.to_owned(), kind });
        }
    }
    let covered: BTreeSet<(String, String)> = edges
        .iter()
        .filter(|edge| edge.kind == Kind::Normal)
        .map(|edge| (edge.from.clone(), edge.to.clone()))
        .collect();
    edges.retain(|edge| edge.kind != Kind::Dev || !covered.contains(&(edge.from.clone(), edge.to.clone())));
    Ok(Workspace { crates, edges })
}

/// Lines `<crate> -> <dependency>`, with ` (dev)` or ` (build)` for those kinds; `#` starts a
/// comment.
fn parse_table(text: &str) -> Result<BTreeSet<Edge>> {
    let mut edges = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = || {
            error(format!("{TABLE} line {}: expected `<crate> -> <dependency> [(dev)|(build)]`", index + 1))
        };
        let (from, rest) = line.split_once(" -> ").ok_or_else(bad)?;
        let (to, kind) = match rest.split_once(' ') {
            None => (rest, Kind::Normal),
            Some((to, "(dev)")) => (to, Kind::Dev),
            Some((to, "(build)")) => (to, Kind::Build),
            Some(_) => return Err(bad()),
        };
        edges.insert(Edge { from: from.trim().to_owned(), to: to.trim().to_owned(), kind });
    }
    Ok(edges)
}

fn compare(actual: &BTreeSet<Edge>, table: &BTreeSet<Edge>) -> Vec<String> {
    let added = actual
        .difference(table)
        .map(|edge| format!("new dependency {edge}: add it to {TABLE} if it belongs"));
    let gone = table
        .difference(actual)
        .map(|edge| format!("{edge} is no longer a dependency: remove its line from {TABLE}"));
    added.chain(gone).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn edge(from: &str, to: &str, kind: Kind) -> Edge {
        Edge { from: from.to_owned(), to: to.to_owned(), kind }
    }

    #[test]
    fn metadata_gives_workspace_edges_with_dev_covered_by_normal() {
        let metadata = json!({"workspace_root": "/work", "packages": [
            {"name": "a", "manifest_path": "/work/crates/a/Cargo.toml", "dependencies": [
                {"name": "b", "kind": null}, {"name": "b", "kind": "dev"}, {"name": "c", "kind": "dev"},
                {"name": "serde", "kind": null}]},
            {"name": "b", "manifest_path": "/work/crates/b/Cargo.toml", "dependencies": [{"name": "c", "kind": "build"}]},
            {"name": "c", "manifest_path": "/work/c/Cargo.toml", "dependencies": []},
        ]});
        let workspace = from_metadata(&metadata).unwrap();
        assert_eq!(workspace.crates["a"], "crates/a");
        assert_eq!(workspace.crates["c"], "c");
        let expected: BTreeSet<Edge> =
            [edge("a", "b", Kind::Normal), edge("a", "c", Kind::Dev), edge("b", "c", Kind::Build)].into();
        assert_eq!(workspace.edges, expected);
    }

    #[test]
    fn table_lines_and_differences() {
        let table = parse_table("# header\na -> b\na -> c (dev)  # tests only\n\nb -> c (build)\n").unwrap();
        assert_eq!(table.len(), 3);
        assert!(parse_table("a b").is_err());
        assert!(parse_table("a -> b (test)").is_err());
        let actual: BTreeSet<Edge> = [edge("a", "b", Kind::Normal), edge("a", "d", Kind::Normal)].into();
        let problems = compare(&actual, &parse_table("a -> b\na -> c (dev)").unwrap());
        assert_eq!(
            problems,
            [
                "new dependency a -> d: add it to xtask/crate-deps.txt if it belongs",
                "a -> c (dev) is no longer a dependency: remove its line from xtask/crate-deps.txt",
            ]
        );
    }
}
