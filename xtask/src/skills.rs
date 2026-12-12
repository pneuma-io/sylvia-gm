//! The Builder skill documents: `app-data/skills` holds the tracked files, and `sylvia-agent`
//! compiles their text in (`builder_texts.json`, `skills`). This check keeps the two the same,
//! as the retired generator did when it exported them: each skill's `SKILL.md`, and each `.md`
//! or `.json` file under its `references/` folder in sorted order, read as text with universal
//! newlines.

use crate::fail;
use crate::util::{self, read_json, read_text, Result};
use std::path::Path;

/// Checks every skill and returns how many files were compared.
pub(crate) fn check(root: &Path) -> Result<usize> {
    let texts = read_json(&root.join("crates/sylvia-agent/src/builder/builder_texts.json"))?;
    let skills = texts["skills"].as_object().cloned().unwrap_or_default();
    if skills.is_empty() {
        fail!("builder_texts.json has no skills");
    }
    let base = root.join("app-data/skills");
    let mut compared = 0;
    for (name, skill) in &skills {
        let directory = skill["directory"].as_str().unwrap_or_default();
        let folder = base.join(directory);
        if directory.is_empty() || !folder.is_dir() {
            fail!("{name}: app-data/skills/{directory} is missing");
        }
        if text(&folder.join("SKILL.md"))? != skill["text"].as_str().unwrap_or_default() {
            fail!("{name}: SKILL.md differs from the compiled-in text");
        }
        compared += 1;
        let references_folder = folder.join("references");
        let on_disk: Vec<String> = if references_folder.is_dir() {
            util::files_under(&references_folder)?
                .into_iter()
                .filter(|relative| relative.ends_with(".md") || relative.ends_with(".json"))
                .map(|relative| format!("references/{relative}"))
                .collect()
        } else {
            Vec::new()
        };
        let compiled: Vec<(String, String)> = skill["references"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|pair| {
                (
                    pair[0].as_str().unwrap_or_default().to_owned(),
                    pair[1].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        if compiled.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>() != on_disk {
            fail!("{name}: the reference files differ from the compiled-in list");
        }
        for (path, body) in compiled {
            if text(&folder.join(&path))? != body {
                fail!("{name}: {path} differs from the compiled-in text");
            }
            compared += 1;
        }
    }
    let folders = std::fs::read_dir(&base).map(|entries| entries.count()).unwrap_or(0);
    if folders != skills.len() {
        fail!("app-data/skills holds {folders} folders for {} skills", skills.len());
    }
    Ok(compared)
}

/// `Path.read_text(encoding="utf-8")`: universal newlines.
fn text(path: &Path) -> Result<String> {
    Ok(read_text(path)?.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_tracked_skills_match_the_compiled_in_texts() {
        assert_eq!(super::check(&crate::util::root()).unwrap(), 10);
    }
}
