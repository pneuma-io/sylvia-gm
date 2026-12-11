//! The desktop host's side of the host command contract (#632).
//!
//! The page reaches the host only through `frontend/host-commands.js`, whose `COMMANDS` table
//! lists every command with the arguments the page sends. This test reads that table, the
//! `generate_handler!` list in `src/lib.rs` and every `#[tauri::command]` function under `src/`,
//! and fails when a command is missing, extra or renamed on either side, or when an argument is
//! added, dropped, renamed or changes between required and optional. Tauri takes arguments in
//! camelCase (`operation_id` arrives as `operationId`) and fills `Option<…>` ones with `None`
//! when absent; the table marks those with a trailing `?`.
//!
//! tests/frontend_host_commands.test.cjs holds the page to the same table.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Arguments = Vec<String>;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn rust_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

fn camel_case(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for character in name.trim_start_matches('_').chars() {
        if character == '_' {
            upper = true;
        } else if upper {
            out.extend(character.to_uppercase());
            upper = false;
        } else {
            out.push(character);
        }
    }
    out
}

/// Splits `text` at top-level commas, ignoring those inside <>, (), [] and {}.
fn split_top_level(text: &str) -> Vec<String> {
    let (mut parts, mut current, mut depth) = (Vec::new(), String::new(), 0i32);
    for character in text.chars() {
        match character {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' | ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    parts.push(current);
    parts.into_iter().map(|part| part.trim().to_string()).filter(|part| !part.is_empty()).collect()
}

/// Arguments Tauri supplies itself rather than taking from the page.
fn injected(kind: &str) -> bool {
    let kind = kind.trim_start_matches("tauri::").trim_start_matches("ipc::");
    ["WebviewWindow", "Window", "Webview", "AppHandle", "State<", "Request<", "Channel<"]
        .iter()
        .any(|prefix| kind.starts_with(prefix))
}

/// Every `#[tauri::command]` function under src/: name -> the arguments the page sends.
fn host_commands() -> BTreeMap<String, Arguments> {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    let mut commands = BTreeMap::new();
    for file in files {
        let text = read(&file);
        for (at, _) in text.match_indices("#[tauri::command]") {
            let rest = &text[at..];
            let fn_at = rest.find("fn ").expect("a command is a function");
            let name_end = rest[fn_at + 3..].find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap();
            let name = &rest[fn_at + 3..fn_at + 3 + name_end];
            let open = fn_at + 3 + rest[fn_at + 3..].find('(').unwrap();
            let mut depth = 0;
            let mut close = open;
            for (offset, character) in rest[open..].char_indices() {
                match character {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = open + offset;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let arguments = split_top_level(&rest[open + 1..close])
                .into_iter()
                .filter_map(|parameter| {
                    let (name, kind) = parameter.split_once(':').expect("name: Type");
                    let kind = kind.trim();
                    (!injected(kind)).then(|| {
                        let optional = if kind.starts_with("Option<") { "?" } else { "" };
                        format!("{}{optional}", camel_case(name.trim().trim_start_matches("mut ")))
                    })
                })
                .collect();
            let previous = commands.insert(name.to_string(), arguments);
            assert!(previous.is_none(), "two #[tauri::command] functions are named {name}");
        }
    }
    commands
}

/// The commands `generate_handler!` registers, by function name.
fn registered() -> Vec<String> {
    let text = read(&root().join("src/lib.rs"));
    let start = text.find("tauri::generate_handler![").expect("generate_handler! in lib.rs");
    let list = &text[start + "tauri::generate_handler![".len()..];
    let list = &list[..list.find(']').unwrap()];
    split_top_level(list).iter().map(|path| path.rsplit("::").next().unwrap().to_string()).collect()
}

/// The page's table in frontend/host-commands.js: `    name: ['argument', 'optional?'],`.
fn page_table() -> BTreeMap<String, Arguments> {
    page_table_from(&read(&root().join("frontend/host-commands.js")))
}

fn page_table_from(text: &str) -> BTreeMap<String, Arguments> {
    let start = text.find("// ---- Host commands ----").expect("the host commands table");
    let end = text.find("// ---- End of host commands ----").expect("the end of the host commands table");
    // An entry may wrap over several lines, so the table is read as one text without comments.
    let code: String = text[start..end]
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ");
    let mut table = BTreeMap::new();
    let mut rest = code.as_str();
    while let Some(open) = rest.find(": [") {
        let name =
            rest[..open].rsplit(|c: char| c.is_whitespace() || c == ',' || c == '{').next().unwrap_or("");
        let close = open + rest[open..].find(']').expect("an argument list ends with ]");
        let arguments = rest[open + 3..close].trim().trim_end_matches(',');
        rest = &rest[close + 1..];
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            continue;
        }
        let arguments: Arguments = split_top_level(arguments)
            .iter()
            .map(|argument| argument.trim().trim_matches('\'').to_string())
            .collect();
        assert!(table.insert(name.to_string(), arguments).is_none(), "host-commands.js lists {name} twice");
    }
    table
}

/// Every way the two sides differ, one line each.
fn differences(host: &BTreeMap<String, Arguments>, page: &BTreeMap<String, Arguments>) -> Vec<String> {
    let mut found = Vec::new();
    for (name, arguments) in host {
        match page.get(name) {
            None => found.push(format!("{name}: the host has it; host-commands.js does not list it")),
            Some(listed) => {
                let mut a = arguments.clone();
                let mut b = listed.clone();
                a.sort();
                b.sort();
                if a != b {
                    found.push(format!(
                        "{name}: the host takes {arguments:?}; host-commands.js lists {listed:?}"
                    ));
                }
            }
        }
    }
    for name in page.keys().filter(|name| !host.contains_key(*name)) {
        found.push(format!("{name}: host-commands.js lists it; the host has no such command"));
    }
    found
}

#[test]
fn every_registered_command_is_a_tauri_command_and_every_command_is_registered() {
    let commands = host_commands();
    let registered = registered();
    let mut unique = registered.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), registered.len(), "generate_handler! registers a command twice");
    for name in &registered {
        assert!(
            commands.contains_key(name),
            "generate_handler! registers {name}, which is not a #[tauri::command]"
        );
    }
    for name in commands.keys() {
        assert!(registered.contains(name), "#[tauri::command] {name} is not registered in generate_handler!");
    }
    assert!(registered.len() > 100, "found only {} commands", registered.len());
}

#[test]
fn host_commands_js_lists_exactly_the_host_commands_and_their_arguments() {
    let found = differences(&host_commands(), &page_table());
    assert!(found.is_empty(), "the page's host command table differs from the host:\n{}", found.join("\n"));
}

#[test]
fn a_renamed_command_or_argument_is_caught() {
    // The same comparison, on deliberately changed copies of the real table.
    let host = host_commands();
    let text = read(&root().join("frontend/host-commands.js"));
    let renamed = page_table_from(&text.replacen("    campaign_index: [],", "    campaign_list: [],", 1));
    let found = differences(&host, &renamed);
    assert!(found.iter().any(|line| line.starts_with("campaign_index: the host has it")), "{found:?}");
    assert!(
        found.iter().any(|line| line.starts_with("campaign_list: host-commands.js lists it")),
        "{found:?}"
    );
    let argument = page_table_from(&text.replacen("'operationId'", "'operation_id'", 1));
    assert_eq!(differences(&host, &argument).len(), 1);
    let optional = page_table_from(&text.replacen("'loadId?'", "'loadId'", 1));
    assert_eq!(differences(&host, &optional).len(), 1);
}

#[test]
fn camel_case_matches_tauri() {
    assert_eq!(camel_case("operation_id"), "operationId");
    assert_eq!(camel_case("expected_content_sha256"), "expectedContentSha256");
    assert_eq!(camel_case("_state"), "state");
    assert_eq!(camel_case("id"), "id");
}
