//! Every YAML file Sylvia ships or tests reads to the same values as on main before #625.
//!
//! The corpus is every `.yaml`/`.yml` file in the repository and every YAML member of every
//! `.sylvia-gm-package` archive in it, each distinct content once. For each, the snapshot
//! (`vectors/yaml_corpus.json`) holds the SHA-256 of the canonical JSON of the loaded value in a
//! typed form (`typed`), as main's two loaders read it before the YAML loader was replaced (#625).
//!
//! The snapshot is matched by content, so a text keeps its check wherever it lives: after a
//! package bump, 0.4.1's shipped texts are read from `tests/fixtures/shipped-0.4.1`. A text main
//! never read must load the same under both loaders.
//!
//! `SYLVIA_YAML_CORPUS_WRITE=1` rewrites the snapshot from the loader in this checkout; only do
//! that on the commit that defines it, never to make a later change pass.

use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_base::pyyaml::{self, Data, Hooks, Loader};
use sylvia_base::{json, Json};

fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Files under `dir` (recursively), skipping build output and dependencies.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | "node_modules" | ".git" | ".github") {
                walk(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

fn u16_at(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// The `.yaml`/`.yml` members of a zip archive: (name, bytes). `None` if it is not a zip.
fn yaml_members(archive: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let end =
        (0..archive.len().saturating_sub(21)).rev().find(|&at| archive[at..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (u16_at(archive, end + 10), u32_at(archive, end + 16));
    let mut members = Vec::new();
    for _ in 0..count {
        assert!(archive[at..].starts_with(b"PK\x01\x02"), "central directory entry");
        let (method, size) = (u16_at(archive, at + 10), u32_at(archive, at + 20));
        let (name_len, extra_len, comment_len) =
            (u16_at(archive, at + 28), u16_at(archive, at + 30), u16_at(archive, at + 32));
        let local = u32_at(archive, at + 42);
        let name = String::from_utf8(archive[at + 46..at + 46 + name_len].to_vec()).unwrap();
        at += 46 + name_len + extra_len + comment_len;
        if !(name.ends_with(".yaml") || name.ends_with(".yml")) {
            continue;
        }
        let data_start = local + 30 + u16_at(archive, local + 26) + u16_at(archive, local + 28);
        let raw = &archive[data_start..data_start + size];
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                let mut out = Vec::new();
                DeflateDecoder::new(raw).read_to_end(&mut out).unwrap();
                out
            }
            other => panic!("{name}: compression method {other}"),
        };
        members.push((name, bytes));
    }
    Some(members)
}

/// Every distinct YAML text in the corpus, by where it was first found.
fn corpus() -> BTreeMap<String, Vec<u8>> {
    let root = checkout();
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut seen = std::collections::HashSet::new();
    let mut out = BTreeMap::new();
    let relative = |path: &Path| path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut add = |source: String, bytes: Vec<u8>| {
            if seen.insert(Sha256::digest(&bytes)) {
                out.insert(source, bytes);
            }
        };
        if name.ends_with(".yaml") || name.ends_with(".yml") {
            add(relative(&path), std::fs::read(&path).unwrap());
        } else if name.ends_with(".sylvia-gm-package") {
            for (member, bytes) in yaml_members(&std::fs::read(&path).unwrap()).unwrap_or_default() {
                add(format!("{}!{member}", relative(&path)), bytes);
            }
        }
    }
    out
}

/// A loaded value as typed JSON: every value names its type, maps keep their order and their
/// keys' types, and floats are spelled exactly. Stricter than plain JSON, and it holds what
/// JSON cannot (a `true` key, a date, a set).
fn typed(data: &Data) -> Json {
    let tagged = |tag: &str, value: Json| serde_json::json!([tag, value]);
    let all = |items: &[Data]| Json::Array(items.iter().map(typed).collect());
    match data {
        Data::None => tagged("none", Json::Null),
        Data::Bool(flag) => tagged("bool", (*flag).into()),
        Data::Int(number) => tagged("int", (*number).into()),
        Data::Float(number) => tagged("float", json::float_repr(*number).into()),
        Data::Str(text) => tagged("str", text.clone().into()),
        Data::Bytes(bytes) => tagged("bytes", hex::encode(bytes).into()),
        Data::Date(date) => tagged("date", date.isoformat().into()),
        Data::DateTime(stamp) => tagged("datetime", stamp.isoformat().into()),
        Data::Tuple(items) => tagged("tuple", all(items)),
        Data::List(items) => tagged("list", all(items)),
        Data::Set(items) => tagged("set", all(items)),
        Data::Dict(pairs) => tagged(
            "dict",
            Json::Array(
                pairs.iter().map(|(key, value)| Json::Array(vec![typed(key), typed(value)])).collect(),
            ),
        ),
    }
}

/// The SHA-256 of the canonical JSON of the typed value `text` loads to with `loader`, or its
/// error.
fn loaded(text: &str, loader: Loader) -> String {
    match pyyaml::load(text, loader, Hooks::default()) {
        Ok(loaded) => match loaded.to_data() {
            Ok(Some(data)) => hex::encode(Sha256::digest(json::canonical_bytes(&typed(&data)))),
            Ok(None) => "empty".into(),
            Err(_) => "recursive".into(),
        },
        Err(error) => format!("error: {error}"),
    }
}

#[test]
fn every_shipped_and_test_yaml_reads_to_main_values() {
    let path = checkout().join("crates/sylvia-base/tests/vectors/yaml_corpus.json");
    let corpus = corpus();
    // 9 repository files and 14 archive members, 19 distinct texts (four files are also archive members).
    assert!(corpus.len() >= 19, "expected the whole corpus, found {}", corpus.len());
    let mut current = serde_json::Map::new();
    for (source, bytes) in &corpus {
        let text = pyyaml::read_text(bytes).unwrap_or_else(|error| panic!("{source}: {error}"));
        let mut entry = serde_json::Map::new();
        entry.insert("content_sha256".into(), hex::encode(Sha256::digest(bytes)).into());
        entry.insert("pure".into(), loaded(&text, Loader::Pure).into());
        entry.insert("c".into(), loaded(&text, Loader::C).into());
        current.insert(source.clone(), Json::Object(entry));
    }
    if std::env::var_os("SYLVIA_YAML_CORPUS_WRITE").is_some() {
        let text = json::dumps(&Json::Object(current), json::Dump::INDENT2.sorted(true));
        std::fs::write(&path, format!("{text}\n")).unwrap();
        return;
    }
    let snapshot: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let snapshot = snapshot.as_object().unwrap();
    // A text is matched by its content, not its path: a package bump replaces a shipped file's
    // content, and the old content lives on in `tests/fixtures/shipped-0.4.1`. Every recorded
    // content must still be in the corpus and read as main read it. A content main never read
    // (a later package version) has no recorded value; it must load, and both loaders must agree,
    // as they do for every recorded content.
    let by_content = |entries: &serde_json::Map<String, Json>| -> BTreeMap<String, (String, Json)> {
        entries
            .iter()
            .map(|(source, entry)| {
                (entry["content_sha256"].as_str().unwrap().to_owned(), (source.clone(), entry.clone()))
            })
            .collect()
    };
    let (recorded, now) = (by_content(snapshot), by_content(&current));
    let mut differences = Vec::new();
    for (content, (source, entry)) in &now {
        match recorded.get(content) {
            Some((_, expected)) if expected == entry => {}
            Some((_, expected)) => differences.push(format!("{source}: main {expected}, now {entry}")),
            None if entry["pure"] == entry["c"]
                && !entry["pure"].as_str().is_some_and(|v| v.starts_with("error: ") || v == "recursive") => {}
            None => differences.push(format!(
                "{source}: a new text that does not load, or that the two loaders read differently ({entry})"
            )),
        }
    }
    for (content, (source, _)) in &recorded {
        if !now.contains_key(content) {
            differences.push(format!("{source} ({content}): in the snapshot, not in the corpus"));
        }
    }
    assert!(differences.is_empty(), "{} inputs differ:\n{}", differences.len(), differences.join("\n"));
}

/// The decided YAML 1.1 edge cases (#625): implicit typing, the tags Sylvia does not read,
/// merge keys, repeated keys, several documents, aliases, and parser leniencies. Each text's
/// outcome under main's two loaders is in `vectors/yaml_edges.json`; a later change to a row is
/// a reviewed difference (`docs/rust-port/differences.md`, "YAML").
const EDGES: &[&str] = &[
    "a: yes\nb: No\nc: on\nd: OFF\ne: y\nf: true\ng: True\nh: FALSE\n",
    "a: ~\nb: null\nc:\nd: Null\n",
    "a: 1_000\nb: 0x1F\nc: 017\nd: 0b101\ne: 1:30\nf: +12\ng: -0\nh: 0o17\n",
    "a: 1e5\nb: 1.0e+5\nc: .inf\nd: -.Inf\ne: .nan\nf: 1_000.5\ng: 1:30.5\nh: 6.8523015e+5\n",
    "a: 2001-12-14\n",
    "a: 2001-12-14t21:59:43.10-05:00\n",
    "a: '2001-12-14'\n",
    "a: !!timestamp 2001-12-14\n",
    "a: !!binary aGVsbG8=\n",
    "a: !!set {x, y}\n",
    "a: !!omap [x: 1, y: 2]\n",
    "a: !!pairs [x: 1, x: 2]\n",
    "a: !!str 12\nb: !!int '12'\nc: !!float 1\nd: !!bool 'yes'\n",
    "a: !custom x\n",
    "base: &b {x: 1, y: 1}\nd:\n  <<: *b\n  y: 2\n",
    "a: 1\na: 2\n",
    "a: 1\n---\nb: 2\n",
    "a: &x [1, 2]\nb: *x\n",
    "a: *missing\n",
    "a: 1\t\n",
    "a: 'x\u{2028}\n   y'\n",
    r#"a: "\u2028"
"#,
    "? [1, 2]\n: x\n",
    "a: [1, 2\n",
    "\u{feff}a: 1\n",
    "",
];

#[test]
fn decided_edge_cases_keep_their_outcomes() {
    let path = checkout().join("crates/sylvia-base/tests/vectors/yaml_edges.json");
    let mut current = Vec::new();
    for text in EDGES {
        let outcome = |loader| match pyyaml::load(text, loader, Hooks::default()) {
            Ok(loaded) => match loaded.to_data() {
                Ok(Some(data)) => serde_json::to_string(&typed(&data)).unwrap(),
                Ok(None) => "empty".into(),
                Err(_) => "recursive".into(),
            },
            Err(error) => format!("{}: {error}", error.class_name()),
        };
        current
            .push(serde_json::json!({"text": text, "pure": outcome(Loader::Pure), "c": outcome(Loader::C)}));
    }
    let current = Json::Array(current);
    if std::env::var_os("SYLVIA_YAML_CORPUS_WRITE").is_some() {
        std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&current).unwrap())).unwrap();
        return;
    }
    let recorded: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut differences = Vec::new();
    for (now, then) in current.as_array().unwrap().iter().zip(recorded.as_array().unwrap()) {
        if now != then {
            differences.push(format!("{:?}:\n  recorded {then}\n  now      {now}", now["text"]));
        }
    }
    assert_eq!(current.as_array().unwrap().len(), recorded.as_array().unwrap().len());
    assert!(differences.is_empty(), "{} edge cases differ:\n{}", differences.len(), differences.join("\n"));
}
