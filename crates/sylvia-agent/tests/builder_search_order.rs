//! The Builder's content search lists its files by path, whatever order the filesystem lists a
//! directory in: the same tree, made in two different orders, gives the same matches, and the
//! 100-match cap keeps the same ones.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_agent::builder::tools::handlers::{builder_workspace_tools, Workspace};
use sylvia_agent::builder::tools::ToolRegistry;
use sylvia_base::{Json, JsonMap};

/// Files over two levels; 34 files with 3 matching lines each, so the cap of 100 cuts the last.
fn tree() -> Vec<(String, String)> {
    let mut files = Vec::new();
    for folder in ["b", "a", "Z", "a/deeper", "m"] {
        for name in ["9.md", "10.md", "x.txt", "A.md", "_.md", "é.md", "b.md"] {
            if files.len() < 34 {
                files.push((
                    format!("{folder}/{name}"),
                    "TODO one\nnothing\nTODO two\nTODO three\n".to_owned(),
                ));
            }
        }
    }
    files.push(("top.md".to_owned(), "TODO at the top\n".to_owned()));
    files
}

fn make(root: &Path, files: &[(String, String)]) {
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn fresh(name: &str) -> PathBuf {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    work
}

fn search(root: &Path, pattern: &str) -> Json {
    let workspace = Arc::new(Workspace::new(root, true));
    let mut registry = ToolRegistry::new();
    for spec in builder_workspace_tools(&workspace, false).unwrap() {
        registry.register(spec);
    }
    let mut params = JsonMap::new();
    params.insert("pattern".into(), Json::from(pattern));
    params.insert("target".into(), Json::from("content"));
    Json::Object(registry.execute("search_files", &params))
}

fn files_of(result: &Json) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for found in result["matches"].as_array().unwrap() {
        let file = found["file"].as_str().unwrap().replace('\\', "/");
        if files.last() != Some(&file) {
            files.push(file);
        }
    }
    files
}

#[test]
fn a_content_search_gives_the_same_matches_whatever_order_the_files_were_made_in() {
    let work = fresh("builder-search-order");
    let (first, second) = (work.join("first"), work.join("second"));
    let files = tree();
    make(&first, &files);
    let mut reversed = files.clone();
    reversed.reverse();
    make(&second, &reversed);

    for pattern in ["TODO", "TODO t", "at the top"] {
        let (one, two) = (search(&first, pattern), search(&second, pattern));
        assert_eq!(one, two, "{pattern}");
        let found = files_of(&one);
        let mut sorted = found.clone();
        sorted.sort();
        assert_eq!(found, sorted, "{pattern}: by path");
    }

    // The cap keeps the first 100 matches in path order: every file but the last ones in that order.
    let capped = search(&first, "TODO");
    assert_eq!(capped["count"], Json::from(100));
    let mut every: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    every.sort();
    let kept = files_of(&capped);
    assert_eq!(kept[..], every[..kept.len()], "the first files in path order");
    let _ = std::fs::remove_dir_all(&work);
}
