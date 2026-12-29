//! `cargo xtask cycles`: the import-cycle guard.
//!
//! For every Rust crate in the checkout (`crates/*`, `src-tauri`, `xtask`) it builds the graph of
//! which source file uses which other file of the same crate, and finds the cycles in it
//! (strongly connected components). Edges come from `use` declarations and from paths written
//! inline (`crate::store::AuthorityStore`, `super::rows::parse`), resolved through `pub use`
//! re-exports to the file that defines the item. Test code is left out: `#[cfg(test)]` items and
//! the files of test-only modules. The crate root (`lib.rs`, `main.rs`) and the `mod.rs` files
//! are hubs that declare and re-export their children; edges to or from them are left out, as in
//! the architecture review.
//!
//! A cycle of up to three files passes (small mutually recursive pairs and trios are fine). A
//! larger one must be named in `xtask/cycles-allowlist.txt`, which lists the knots still waiting
//! to be broken and the engine executor's designed recursion. The command fails on a cycle of
//! more than three files that no entry covers, and on an entry that matches no cycle,
//! so the list only shrinks.
//!
//! `cargo xtask cycles --list` prints every cycle, small ones included, with its internal edges.
//!
//! Like any reading of source text, it doesn't see links made by macros or trait dispatch.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// Cycles of at most this many files pass without an allowlist entry.
const SMALL: usize = 3;
const ALLOWLIST: &str = "xtask/cycles-allowlist.txt";

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let list = match arguments {
        [] => false,
        [flag] if flag == "--list" => true,
        _ => {
            eprintln!("usage: cargo xtask cycles [--list]");
            return 2;
        }
    };
    let graphs = match crate_graphs(root) {
        Ok(graphs) => graphs,
        Err(message) => {
            eprintln!("cycles: {message}");
            return 1;
        }
    };
    let mut cycles: Vec<Vec<String>> = Vec::new();
    for graph in &graphs {
        for component in strongly_connected(&graph.edges) {
            if component.len() > 1 {
                cycles.push(component);
            }
        }
    }
    cycles.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    let edges: BTreeMap<&String, &BTreeSet<String>> =
        graphs.iter().flat_map(|graph| graph.edges.iter()).collect();
    if list {
        let files: usize = cycles.iter().map(Vec::len).sum();
        println!("{} cycles over {} files (hubs left out)", cycles.len(), files);
        for cycle in &cycles {
            let members: BTreeSet<&String> = cycle.iter().collect();
            let inner: usize =
                cycle.iter().map(|file| edges[file].iter().filter(|to| members.contains(to)).count()).sum();
            println!("-- {} files, {} internal edges", cycle.len(), inner);
            for file in cycle {
                let to: Vec<&str> =
                    edges[file].iter().filter(|to| members.contains(to)).map(|to| short(to)).collect();
                println!("   {file} -> {}", to.join(", "));
            }
        }
        return 0;
    }

    let allowlist = match read_allowlist(&root.join(ALLOWLIST)) {
        Ok(entries) => entries,
        Err(message) => {
            eprintln!("cycles: {message}");
            return 1;
        }
    };
    let mut failed = false;
    let mut used = vec![false; allowlist.len()];
    for cycle in cycles.iter().filter(|cycle| cycle.len() > SMALL) {
        let files: BTreeSet<String> = cycle.iter().cloned().collect();
        match allowlist.iter().position(|entry| files.is_subset(&entry.files)) {
            Some(index) => used[index] = true,
            None => {
                failed = true;
                println!("a cycle of {} files is not in {ALLOWLIST}:", cycle.len());
                for file in cycle {
                    println!("   {file}");
                }
            }
        }
    }
    for (entry, used) in allowlist.iter().zip(&used) {
        if !used {
            failed = true;
            println!(
                "{ALLOWLIST}:{}: \"{}\" no longer matches a cycle of more than {SMALL} files; \
                 remove the entry",
                entry.line, entry.name
            );
        }
    }
    if failed {
        println!(
            "FAIL: break the cycle by moving shared items into a leaf module (or, for a knot that \
             is meant to be there, name it in {ALLOWLIST}); `cargo xtask cycles --list` shows \
             every cycle"
        );
        1
    } else {
        let allowed = used.len();
        println!(
            "PASS: no import cycle of more than {SMALL} files outside the {allowed} allowed in \
             {ALLOWLIST}"
        );
        0
    }
}

fn short(file: &str) -> &str {
    file.split_once("/src/").map_or(file, |(_, rest)| rest)
}

struct AllowEntry {
    name: String,
    line: usize,
    files: BTreeSet<String>,
}

/// The allowlist: `[name]` starts an entry, each following line names one file of it
/// (repository-relative, `/` separators). `#` starts a comment.
fn read_allowlist(path: &Path) -> Result<Vec<AllowEntry>, String> {
    let text =
        fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut entries: Vec<AllowEntry> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            entries.push(AllowEntry { name: name.to_owned(), line: index + 1, files: BTreeSet::new() });
        } else if let Some(entry) = entries.last_mut() {
            entry.files.insert(line.to_owned());
        } else {
            return Err(format!("{ALLOWLIST}:{}: a file before any [entry]", index + 1));
        }
    }
    Ok(entries)
}

// ---------------------------------------------------------------- the graph

struct CrateGraph {
    /// file -> the files of the same crate it uses (hubs and test code left out).
    edges: BTreeMap<String, BTreeSet<String>>,
}

/// Each crate's `src` folder.
fn crate_sources(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut sources: Vec<PathBuf> = Vec::new();
    let crates = root.join("crates");
    let mut names: Vec<PathBuf> = fs::read_dir(&crates)
        .map_err(|error| format!("cannot list {}: {error}", crates.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    names.sort();
    sources.extend(names.into_iter().map(|path| path.join("src")));
    sources.push(root.join("src-tauri/src"));
    sources.push(root.join("xtask/src"));
    Ok(sources)
}

fn crate_graphs(root: &Path) -> Result<Vec<CrateGraph>, String> {
    let sources = crate_sources(root)?;
    let patterns = Patterns::new();
    let mut graphs = Vec::new();
    for src in sources.into_iter().filter(|src| src.is_dir()) {
        graphs.push(scan_crate(root, &src, &patterns)?);
    }
    Ok(graphs)
}

/// Every crate's source files, by repository path, without comments, literals and test code.
pub(crate) fn source_without_tests(root: &Path) -> Result<Vec<(String, String)>, String> {
    let patterns = Patterns::new();
    let mut sources = Vec::new();
    for src in crate_sources(root)?.into_iter().filter(|src| src.is_dir()) {
        let (_, infos) = read_crate(root, &src, &patterns)?;
        let test_files = test_files(&infos);
        let shipped = infos.into_iter().filter(|info| !below_any(&info.module, &test_files));
        sources.extend(shipped.map(|info| (info.path, info.text)));
    }
    Ok(sources)
}

struct Patterns {
    use_statement: Regex,
    inline_path: Regex,
    definition: Regex,
    test_cfg: Regex,
    test_module: Regex,
    token: Regex,
}

impl Patterns {
    fn new() -> Self {
        let compile = |pattern: &str| Regex::new(pattern).expect("a valid pattern");
        Patterns {
            use_statement: compile(r"\b(pub(?:\([^)]*\))?\s+)?use\s+([^;]+);"),
            inline_path: compile(r"(^|[^\w:])((?:crate|super|self|[a-z_][a-z0-9_]*)(?:::[A-Za-z_]\w*)+)"),
            definition: compile(
                r"\b(?:fn|struct|enum|trait|type|const|static|union|mod)\s+([A-Za-z_]\w*)|macro_rules!\s*(\w+)",
            ),
            test_cfg: compile(r"#\[cfg\((?:all\()?\s*test\b[^\]]*\]"),
            test_module: compile(r"^(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;"),
            token: compile(r"::|[{},;*]|r#\w+|\w+"),
        }
    }
}

type Module = Vec<String>;

struct FileInfo {
    path: String,
    module: Module,
    text: String,
    test_modules: Vec<String>,
}

/// A path resolved to an absolute module path inside this crate (other crates are ignored).
type Bindings = BTreeMap<String, Module>;

/// A crate's modules by path, and its files without comments, literals and test items.
type CrateFiles = (BTreeMap<Module, String>, Vec<FileInfo>);

fn read_crate(root: &Path, src: &Path, patterns: &Patterns) -> Result<CrateFiles, String> {
    let mut files = Vec::new();
    collect_rs(src, &mut files)?;
    files.sort();
    let mut modules: BTreeMap<Module, String> = BTreeMap::new();
    let mut infos: Vec<FileInfo> = Vec::new();
    for file in files {
        let relative = file.strip_prefix(src).expect("under src");
        let mut parts: Vec<String> =
            relative.iter().map(|part| part.to_string_lossy().into_owned()).collect();
        let last = parts.pop().expect("a file name");
        let stem = last.trim_end_matches(".rs").to_owned();
        let module: Module = if parts.is_empty() && (stem == "lib" || stem == "main") {
            Vec::new()
        } else if stem == "mod" {
            parts
        } else {
            parts.push(stem);
            parts
        };
        let path = file
            .strip_prefix(root)
            .map_err(|_| format!("{} is outside the checkout", file.display()))?
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if module.is_empty() && modules.contains_key(&module) {
            continue; // a binary's main.rs beside lib.rs: keep lib.rs as the root
        }
        let raw = fs::read_to_string(&file).map_err(|error| format!("cannot read {path}: {error}"))?;
        let (text, test_modules) = strip_test_code(&blank_comments_and_literals(&raw), patterns);
        modules.insert(module.clone(), path.clone());
        infos.push(FileInfo { path, module, text, test_modules });
    }
    Ok((modules, infos))
}

/// Test-only files: `#[cfg(test)] mod x;` and everything below it.
fn test_files(infos: &[FileInfo]) -> BTreeSet<Module> {
    let mut test_files: BTreeSet<Module> = BTreeSet::new();
    for info in infos {
        for name in &info.test_modules {
            let mut child = info.module.clone();
            child.push(name.clone());
            test_files.insert(child);
        }
    }
    test_files
}

fn below_any(module: &Module, parents: &BTreeSet<Module>) -> bool {
    parents.iter().any(|parent| module.starts_with(parent.as_slice()))
}

fn scan_crate(root: &Path, src: &Path, patterns: &Patterns) -> Result<CrateGraph, String> {
    let ident = crate_ident(src);
    let (modules, infos) = read_crate(root, src, patterns)?;
    let test_files = test_files(&infos);
    let is_test = |module: &Module| below_any(module, &test_files);

    // Definitions, re-exports and glob re-exports per file.
    let mut definitions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut reexports: BTreeMap<String, BTreeMap<String, Module>> = BTreeMap::new();
    let mut globs: BTreeMap<String, Vec<Module>> = BTreeMap::new();
    let mut uses: BTreeMap<String, Vec<Module>> = BTreeMap::new();
    let mut bindings_of: BTreeMap<String, Bindings> = BTreeMap::new();
    for info in &infos {
        let names: BTreeSet<String> = patterns
            .definition
            .captures_iter(&info.text)
            .filter_map(|captures| captures.get(1).or_else(|| captures.get(2)))
            .map(|name| name.as_str().to_owned())
            .collect();
        definitions.insert(info.path.clone(), names);

        let mut pending: Vec<(Vec<String>, Option<String>, bool)> = Vec::new();
        for captures in patterns.use_statement.captures_iter(&info.text) {
            let public = captures.get(1).is_some();
            for (segments, alias) in parse_use_tree(&captures[2], patterns) {
                pending.push((segments, alias, public));
            }
        }
        let mut bindings = Bindings::new();
        // Two passes, so a `use` of a name another `use` binds resolves.
        for _ in 0..2 {
            for (segments, alias, _) in &pending {
                let plain: Vec<String> = segments.iter().filter(|s| *s != "*").cloned().collect();
                if let (Some(absolute), Some(alias)) =
                    (absolute(&ident, &modules, &info.module, &plain, &bindings), alias)
                {
                    if alias != "_" {
                        bindings.insert(alias.clone(), absolute);
                    }
                }
            }
        }
        let mut file_uses = Vec::new();
        for (segments, alias, public) in &pending {
            let glob = segments.last().is_some_and(|s| s == "*");
            let plain: Vec<String> = segments.iter().filter(|s| *s != "*").cloned().collect();
            let Some(absolute) = absolute(&ident, &modules, &info.module, &plain, &bindings) else {
                continue;
            };
            file_uses.push(absolute.clone());
            if *public {
                if glob {
                    globs.entry(info.path.clone()).or_default().push(absolute);
                } else if let Some(alias) = alias {
                    reexports.entry(info.path.clone()).or_default().insert(alias.clone(), absolute);
                }
            }
        }
        // Paths written inline, outside `use` declarations.
        let body = patterns.use_statement.replace_all(&info.text, "");
        for captures in patterns.inline_path.captures_iter(&body) {
            let segments: Vec<String> = captures[2].split("::").map(str::to_owned).collect();
            if let Some(absolute) = absolute(&ident, &modules, &info.module, &segments, &bindings) {
                file_uses.push(absolute);
            }
        }
        uses.insert(info.path.clone(), file_uses);
        bindings_of.insert(info.path.clone(), bindings);
    }

    let resolver = Resolver { modules: &modules, definitions, reexports, globs };
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for info in &infos {
        if is_test(&info.module) || is_hub(&info.path) {
            continue;
        }
        let targets = edges.entry(info.path.clone()).or_default();
        for absolute in &uses[&info.path] {
            if let Some((target, target_module)) = resolver.resolve(absolute, 0) {
                if target != info.path && !is_hub(&target) && !is_test(&target_module) {
                    targets.insert(target);
                }
            }
        }
    }
    Ok(CrateGraph { edges })
}

/// A crate root (`src/lib.rs`, `src/main.rs`) or a `mod.rs`.
fn is_hub(path: &str) -> bool {
    path.ends_with("/mod.rs") || path.ends_with("/src/lib.rs") || path.ends_with("/src/main.rs")
}

fn crate_ident(src: &Path) -> String {
    let name = src
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name == "src-tauri" {
        "sylvia_gm".to_owned()
    } else {
        name.replace('-', "_")
    }
}

fn collect_rs(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries =
        fs::read_dir(directory).map_err(|error| format!("cannot list {}: {error}", directory.display()))?;
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.is_dir() {
            collect_rs(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// The absolute module path (inside this crate) a path names, or None when it names something
/// outside the crate (another crate, `std`, a local variable's method path...).
fn absolute(
    ident: &str,
    modules: &BTreeMap<Module, String>,
    current: &Module,
    segments: &[String],
    bindings: &Bindings,
) -> Option<Module> {
    let (head, rest) = segments.split_first()?;
    let join =
        |base: &[String], rest: &[String]| -> Module { base.iter().chain(rest.iter()).cloned().collect() };
    match head.as_str() {
        "crate" => Some(rest.to_vec()),
        "self" => Some(join(current, rest)),
        "super" => {
            let mut base = current.clone();
            let mut rest = segments;
            while let Some((first, tail)) = rest.split_first() {
                if first != "super" {
                    break;
                }
                base.pop();
                rest = tail;
            }
            Some(join(&base, rest))
        }
        _ if head == ident => Some(rest.to_vec()),
        _ => {
            if let Some(bound) = bindings.get(head) {
                return Some(join(bound, rest));
            }
            let mut child = current.clone();
            child.push(head.clone());
            if modules.contains_key(&child) {
                return Some(join(current, segments));
            }
            if current.is_empty() && modules.contains_key(&vec![head.clone()]) {
                return Some(segments.to_vec());
            }
            None
        }
    }
}

struct Resolver<'a> {
    modules: &'a BTreeMap<Module, String>,
    definitions: BTreeMap<String, BTreeSet<String>>,
    reexports: BTreeMap<String, BTreeMap<String, Module>>,
    globs: BTreeMap<String, Vec<Module>>,
}

impl Resolver<'_> {
    /// The file an absolute path lands in: the deepest module file it names, followed through
    /// `pub use` re-exports of the item after it.
    fn resolve(&self, segments: &[String], depth: usize) -> Option<(String, Module)> {
        let mut module: Module = Vec::new();
        let mut index = 0;
        while index < segments.len() {
            let mut next = module.clone();
            next.push(segments[index].clone());
            if !self.modules.contains_key(&next) {
                break;
            }
            module = next;
            index += 1;
        }
        let path = self.modules.get(&module)?;
        if index < segments.len() && depth < 6 {
            let name = &segments[index];
            if let Some(target) = self.reexports.get(path).and_then(|names| names.get(name)) {
                let mut through = target.clone();
                through.extend(segments[index + 1..].iter().cloned());
                if let Some(hit) = self.resolve(&through, depth + 1) {
                    return Some(hit);
                }
            }
            let defined = self.definitions.get(path).is_some_and(|names| names.contains(name));
            if !defined {
                for glob in self.globs.get(path).into_iter().flatten() {
                    let mut through = glob.clone();
                    through.extend(segments[index..].iter().cloned());
                    if let Some(hit) = self.resolve(&through, depth + 1) {
                        if !hit.1.is_empty() {
                            return Some(hit);
                        }
                    }
                }
            }
        }
        Some((path.clone(), module))
    }
}

// ---------------------------------------------------------------- reading Rust text

/// Blank comments, and the contents of string and character literals, keeping every newline so
/// the text keeps its shape.
fn blank_comments_and_literals(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = chars.clone();
    let count = chars.len();
    let blank = |out: &mut Vec<char>, from: usize, to: usize| {
        for character in out.iter_mut().take(to.min(count)).skip(from) {
            if *character != '\n' {
                *character = ' ';
            }
        }
    };
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < count {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            let mut j = i;
            while j < count && chars[j] != '\n' {
                j += 1;
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == '/' && next == Some('*') {
            let (mut depth, mut j) = (1, i + 2);
            while j < count && depth > 0 {
                if chars[j] == '/' && chars.get(j + 1) == Some(&'*') {
                    depth += 1;
                    j += 2;
                } else if chars[j] == '*' && chars.get(j + 1) == Some(&'/') {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == 'r'
            && (i == 0 || !ident(chars[i - 1]) || (chars[i - 1] == 'b' && (i < 2 || !ident(chars[i - 2]))))
            && matches!(next, Some('#') | Some('"'))
        {
            let mut j = i + 1;
            while j < count && chars[j] == '#' {
                j += 1;
            }
            if chars.get(j) != Some(&'"') {
                i += 1; // a raw identifier (`r#type`)
                continue;
            }
            let hashes = j - i - 1;
            let start = j + 1;
            let mut end = start;
            while end < count {
                if chars[end] == '"' && (1..=hashes).all(|h| chars.get(end + h) == Some(&'#')) {
                    break;
                }
                end += 1;
            }
            blank(&mut out, start, end);
            i = end + 1 + hashes;
        } else if c == '"' {
            let mut j = i + 1;
            while j < count && chars[j] != '"' {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            blank(&mut out, i + 1, j);
            i = j + 1;
        } else if c == '\'' {
            if next == Some('\\') {
                let mut j = i + 2;
                if chars.get(j) == Some(&'\'') {
                    j += 1; // '\''
                }
                while j < count && chars[j] != '\'' {
                    j += 1;
                }
                blank(&mut out, i + 1, j);
                i = j + 1;
            } else if chars.get(i + 2) == Some(&'\'') {
                blank(&mut out, i + 1, i + 2);
                i += 3;
            } else {
                i += 1; // a lifetime
            }
        } else {
            i += 1;
        }
    }
    out.into_iter().collect()
}

/// Blank `#[cfg(test)]` items. Returns the text and the names of out-of-line test modules
/// (`#[cfg(test)] mod name;`).
fn strip_test_code(text: &str, patterns: &Patterns) -> (String, Vec<String>) {
    let bytes = text.as_bytes();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut test_modules = Vec::new();
    for found in patterns.test_cfg.find_iter(text) {
        let mut j = found.end();
        loop {
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if text[j..].starts_with("#[") {
                j = text[j..].find(']').map_or(bytes.len(), |end| j + end + 1);
            } else {
                break;
            }
        }
        if let Some(captures) = patterns.test_module.captures(&text[j..]) {
            test_modules.push(captures[1].to_owned());
            spans.push((found.start(), j + captures[0].len()));
            continue;
        }
        let semicolon = text[j..].find(';').map(|k| j + k);
        let brace = text[j..].find('{').map(|k| j + k);
        match (brace, semicolon) {
            (Some(brace), semicolon) if semicolon.is_none_or(|semicolon| brace < semicolon) => {
                spans.push((found.start(), matching_brace(bytes, brace)));
            }
            (_, Some(semicolon)) => spans.push((found.start(), semicolon + 1)),
            _ => {}
        }
    }
    let mut out = bytes.to_vec();
    for (from, to) in spans {
        for byte in &mut out[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    // Only ASCII bytes were replaced, by ASCII, and comments and literals are already blank.
    (String::from_utf8_lossy(&out).into_owned(), test_modules)
}

fn matching_brace(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, byte) in bytes.iter().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    bytes.len()
}

/// Expand `a::{b, c::d as e, f::*}` into `[(path, alias)]`; the alias is None for a glob.
fn parse_use_tree(text: &str, patterns: &Patterns) -> Vec<(Vec<String>, Option<String>)> {
    let tokens: Vec<&str> = patterns.token.find_iter(text).map(|m| m.as_str()).collect();
    let mut position = 0;
    let mut out = Vec::new();
    use_tree(&tokens, &mut position, &[], &mut out);
    out
}

fn use_tree(
    tokens: &[&str],
    position: &mut usize,
    prefix: &[String],
    out: &mut Vec<(Vec<String>, Option<String>)>,
) {
    let mut path: Vec<String> = prefix.to_vec();
    let finish = |path: Vec<String>, out: &mut Vec<(Vec<String>, Option<String>)>| {
        let mut path = path;
        if path.last().is_some_and(|last| last == "self") {
            path.pop();
        }
        if let Some(last) = path.last().cloned() {
            out.push((path, Some(last)));
        }
    };
    while *position < tokens.len() {
        let token = tokens[*position];
        match token {
            "{" => {
                *position += 1;
                while *position < tokens.len() && tokens[*position] != "}" {
                    if tokens[*position] == "," {
                        *position += 1;
                        continue;
                    }
                    use_tree(tokens, position, &path, out);
                }
                *position += 1;
                return;
            }
            "*" => {
                *position += 1;
                let mut glob = path.clone();
                glob.push("*".to_owned());
                out.push((glob, None));
                return;
            }
            "::" => *position += 1,
            "," | "}" | ";" => {
                if path.len() != prefix.len() {
                    finish(path, out);
                }
                return;
            }
            "as" => {
                *position += 1;
                let alias = tokens.get(*position).map(|alias| (*alias).to_owned());
                *position += 1;
                if path.last().is_some_and(|last| last == "self") {
                    path.pop();
                }
                out.push((path, alias));
                return;
            }
            _ => {
                path.push(token.trim_start_matches("r#").to_owned());
                *position += 1;
            }
        }
    }
    if path.len() != prefix.len() {
        finish(path, out);
    }
}

// ---------------------------------------------------------------- cycles

/// Tarjan's strongly connected components, iteratively. Each component's files are sorted.
fn strongly_connected(edges: &BTreeMap<String, BTreeSet<String>>) -> Vec<Vec<String>> {
    let nodes: Vec<&String> = edges.keys().collect();
    let index_of: BTreeMap<&String, usize> =
        nodes.iter().enumerate().map(|(index, node)| (*node, index)).collect();
    let adjacency: Vec<Vec<usize>> = nodes
        .iter()
        .map(|node| edges[*node].iter().filter_map(|to| index_of.get(to).copied()).collect())
        .collect();
    let count = nodes.len();
    let mut index = vec![usize::MAX; count];
    let mut low = vec![0; count];
    let mut on_stack = vec![false; count];
    let mut stack: Vec<usize> = Vec::new();
    let mut next = 0;
    let mut components = Vec::new();
    for start in 0..count {
        if index[start] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(start, 0)];
        index[start] = next;
        low[start] = next;
        next += 1;
        stack.push(start);
        on_stack[start] = true;
        while let Some(&mut (node, ref mut child)) = work.last_mut() {
            if *child < adjacency[node].len() {
                let to = adjacency[node][*child];
                *child += 1;
                if index[to] == usize::MAX {
                    index[to] = next;
                    low[to] = next;
                    next += 1;
                    stack.push(to);
                    on_stack[to] = true;
                    work.push((to, 0));
                } else if on_stack[to] {
                    low[node] = low[node].min(index[to]);
                }
            } else {
                work.pop();
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[node]);
                }
                if low[node] == index[node] {
                    let mut component = Vec::new();
                    while let Some(member) = stack.pop() {
                        on_stack[member] = false;
                        component.push(nodes[member].clone());
                        if member == node {
                            break;
                        }
                    }
                    component.sort();
                    components.push(component);
                }
            }
        }
    }
    components
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(pairs: &[(&str, &str)]) -> BTreeMap<String, BTreeSet<String>> {
        let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (from, to) in pairs {
            edges.entry((*from).to_owned()).or_default().insert((*to).to_owned());
            edges.entry((*to).to_owned()).or_default();
        }
        edges
    }

    #[test]
    fn finds_cycles_and_leaves_chains_alone() {
        let edges = graph(&[("a", "b"), ("b", "c"), ("c", "a"), ("c", "d"), ("d", "e")]);
        let mut cycles: Vec<Vec<String>> =
            strongly_connected(&edges).into_iter().filter(|c| c.len() > 1).collect();
        cycles.sort();
        assert_eq!(cycles, vec![vec!["a".to_owned(), "b".to_owned(), "c".to_owned()]]);
    }

    #[test]
    fn expands_use_trees() {
        let patterns = Patterns::new();
        let parsed = parse_use_tree("crate::{a::{self, B}, c::d as e, f::*}", &patterns);
        let expected: Vec<(Vec<String>, Option<String>)> = vec![
            (vec!["crate".into(), "a".into()], Some("a".into())),
            (vec!["crate".into(), "a".into(), "B".into()], Some("B".into())),
            (vec!["crate".into(), "c".into(), "d".into()], Some("e".into())),
            (vec!["crate".into(), "f".into(), "*".into()], None),
        ];
        assert_eq!(parsed, expected);
    }

    #[test]
    fn blanks_comments_strings_and_test_code() {
        let patterns = Patterns::new();
        let source = "use crate::a; // crate::b\nlet s = \"crate::c\";\nlet r = r#\"crate::d\"#;\n\
                      #[cfg(test)]\nmod tests { use crate::e; }\n#[cfg(test)]\nmod more;\n";
        let (text, test_modules) = strip_test_code(&blank_comments_and_literals(source), &patterns);
        assert!(text.contains("crate::a"));
        for hidden in ["crate::b", "crate::c", "crate::d", "crate::e"] {
            assert!(!text.contains(hidden), "{hidden} should be blank");
        }
        assert_eq!(test_modules, vec!["more".to_owned()]);
        assert_eq!(text.lines().count(), source.lines().count());
    }

    #[test]
    fn hubs_are_crate_roots_and_mod_files() {
        assert!(is_hub("crates/sylvia-store/src/lib.rs"));
        assert!(is_hub("crates/sylvia-owner/src/main.rs"));
        assert!(is_hub("crates/sylvia-owner/src/commands/mod.rs"));
        assert!(!is_hub("crates/sylvia-owner/src/commands/main.rs"));
        assert!(!is_hub("crates/sylvia-store/src/store.rs"));
    }
}
