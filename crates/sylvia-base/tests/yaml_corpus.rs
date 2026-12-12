//! Every YAML file Sylvia ships or tests reads to the same values as the recorded snapshot.
//!
//! The corpus is every `.yaml`/`.yml` file in the repository and every YAML member of every
//! `.sylvia-gm-package` archive in it, each distinct content once. For each, the snapshot
//! (`vectors/yaml_corpus.json`) holds the SHA-256 of the canonical JSON of the loaded value in a
//! typed form (`typed`), as both loaders read it when the snapshot was recorded.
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
use sylvia_base::yaml::{self, Data, Hooks, Loader, NodeId, NodeKind, Value, YamlError};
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
    match yaml::load(text, loader, Hooks::default()) {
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
        let text = yaml::read_text(bytes).unwrap_or_else(|error| panic!("{source}: {error}"));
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

/// The decided YAML 1.1 edge cases: implicit typing, explicit tags, the types Sylvia does not
/// read, merge keys, repeated keys, aliases, scalar styles, documents and broken text. Each
/// text's outcome is recorded in `vectors/yaml_edges.json` under every way Sylvia reads YAML:
///
/// - `pure` and `c`: [`yaml::load`] with each [`Loader`] (they differ only in two error texts);
/// - `safe`: [`yaml::safe_load`], configuration and the provider settings file;
/// - `runtime`: package runtimes as authored (every written key unique text, merges included);
/// - `source`: Ruleset sources (every key unique text once merges are applied);
/// - `dump`: [`yaml::safe_dump`] of `safe`'s value, so shared containers and the text written
///   back are pinned too.
///
/// The caller's graph limits are not applied here; `sylvia-domain`'s YAML tests cover them. A
/// later change to a row is a reviewed difference (`docs/rust-port/differences.md`, "YAML").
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
    // Implicit booleans and nulls: only these spellings resolve.
    "a: yEs\nb: Y\nc: n\nd: NO\ne: oN\nf: ofF\ng: TRUE\nh: tRUE\n",
    "a: NULL\nb: nULL\nc: '~'\nd: \"null\"\ne: Nil\n",
    // Implicit integers: signs, zeros, underscores, octal, hex, binary, base 60.
    "a: 0\nb: -0\nc: +0\nd: 00\ne: 08\nf: 0_\ng: 1__0\nh: _1\n",
    "a: 0x_1F\nb: +0x1f\nc: -0b11\nd: 0b\ne: 0x\nf: 0b2\ng: 0xG\nh: 0o7\n",
    "a: 190:20:30\nb: -1:30\nc: 1:60\nd: 1:5:7\ne: 1_0:00\nf: 0:30\ng: +1:0\n",
    "a: 9223372036854775807\nb: -9223372036854775808\nc: 0x7FFFFFFFFFFFFFFF\nd: -0x8000000000000000\ne: 0777777777777777777777\n",
    "a: 0x8000000000000000\n",
    "a: 0b10000000000000000000000000000000000000000000000000000000000000000\n",
    "a: 1:0:0:0:0:0:0:0:0:0:0:0\n",
    // Implicit floats.
    "a: 1.\nb: .5\nc: -.5\nd: +1.5\ne: 1.5e-3\nf: 1.5E+3\ng: 1.0e5\nh: 1.e+5\n",
    "a: .Inf\nb: +.inf\nc: -.INF\nd: .NAN\ne: .NaN\nf: .nan\ng: -.nan\nh: .infinity\n",
    "a: 1_2.3_4\nb: 0.1\nc: 1:30.5\nd: -1:30.25\ne: 1e-5\nf: 2.5e+400\ng: 1.7976931348623157e+308\n",
    "a: 0.1000000000000000055511151231257827\nb: 123456789012345678901234567890.5\nc: 1:0:0:0:0:0:0:0:0:0:0:0:0.5\n",
    "? .nan\n: a\n? .nan\n: b\n? .NaN\n: c\n",
    // Dates and times: refused by `load`, built by `safe_load`.
    "a: 2001-12-14t21:59:43.10-05:00\nb: 2001-12-14 21:59:43.10 -5\nc: 2001-12-15T02:59:43.1Z\nd: 2002-12-14\ne: 2001-12-14 21:59:43.123456789\nf: 2001-1-1 1:00:00\ng: 2000-02-29\n",
    "? 2001-12-14 21:59:43+01:00\n: a\n? 2001-12-14 20:59:43Z\n: b\n? 2001-12-14 20:59:43\n: c\n",
    "a: !!timestamp x\n",
    "a: !!timestamp [1]\n",
    "a: 2001-13-01\n",
    "a: 2001-02-29\n",
    "a: 0000-01-01\n",
    "a: 2001-12-14 25:00:00\n",
    "a: 2001-12-14 21:61:00\n",
    "a: 2001-12-14 21:59:43 +24\n",
    // Explicit tags on values their type does not usually spell.
    "a: !!int '0x1F'\n",
    "a: !!int ' 12 '\n",
    "a: !!int '\u{661}\u{662}'\n",
    "a: !!int 1.5\n",
    "a: !!int ''\n",
    "a: !!int x\n",
    "a: !!float '1e5'\n",
    "a: !!float ' 1.5 '\n",
    "a: !!float 'inf'\n",
    "a: !!float ''\n",
    "a: !!float x\n",
    "a: !!bool 'ON'\n",
    "a: !!bool x\n",
    "a: !!null 'hello'\n",
    "a: !!str null\nb: !!str 1.5\nc: !!str\n",
    "a: !!str [1]\n",
    "a: !!seq x\n",
    "a: !!map x\n",
    "a: !!map [x]\n",
    "a: !!map ''\n",
    "a: !<tag:yaml.org,2002:str> 1\n",
    "%TAG !e! tag:yaml.org,2002:\n---\na: !e!int '7'\n",
    "a: ! 12\n",
    "a: !!python/tuple [1]\n",
    "a: !!merge x\n",
    // `=` keys.
    "a: !!int {=: 5}\n",
    "=: 1\n",
    "a: {=: 1, b: 2}\n",
    // Merge keys.
    "a: &a {x: 1}\nb: &b {x: 2, y: 2}\nc:\n  <<: [*a, *b]\n  z: 3\n",
    "a: &a {x: 1}\nc:\n  z: 3\n  <<: *a\n",
    "a: &a {x: 1}\nc: {<<: *a, x: 5}\n",
    "a: &a {x: 1, <<: {y: 2}}\nb: {<<: *a}\n",
    "a: {<<: {x: 1}, <<: {y: 2}}\n",
    "a: &a {x: [1]}\nb: {<<: *a}\n",
    "&a {<<: *a}\n",
    "a: {<<: 1}\n",
    "a: {<<: [1]}\n",
    "a: &a [1]\nb: {<<: *a}\n",
    // Keys that compare equal, and keys that cannot be keys.
    "1: a\n'1': b\n",
    "true: a\n1: b\n1.0: c\n",
    "null: a\n~: b\n",
    "? {a: 1}\n: x\n",
    "? a\n",
    "? \n: \n",
    "a: 1\nA: 2\n",
    // Aliases and anchors.
    "a: &x {k: [1]}\nb: *x\nc: *x\n",
    "a: &x 1\nb: *x\n",
    "a: &x 1\nb: &x 2\nc: *x\n",
    "&a [*a]\n",
    "a: &a {b: *a}\n",
    "a: *x\nb: &x 1\n",
    "a: &anchor\n",
    // Scalar styles.
    "a: |\n  line1\n  line2\n\nb: >\n  folded\n  text\n\n  para\nc: |-\n  strip\nd: |+\n  keep\n\ne: x\n",
    "a: 'it''s'\nb: \"tab\\tnew\\nline\"\nc: \"\\x41\\u00e9\\U0001F3B2\"\nd: \"\\N\\_\\L\\P\"\ne: plain # comment\nf: a#b\n",
    "a: multi\n  line\n  plain\nb: 'x\n\n  y'\nc: \"\\/\"\n",
    "- a\n- - b\n  - c\n- {d: e}\n",
    "a:\n- 1\n- 2\n",
    "[a, b, {c: d}, [e], {f}]\n",
    "a: \u{85}b\n",
    "a: x\u{2028}y\n",
    "a: \u{feff}e\n",
    "a:\tb\n",
    "\ta: 1\n",
    "a: [1,\t2]\n",
    // Documents and directives.
    "a: b\n...\n",
    "--- |\n  root block\n",
    "%YAML 1.1\n---\na: 1\n",
    "%YAML 1.2\n---\na: 1\n",
    "%YAML 2.0\n---\na: 1\n",
    "%FOO bar\n---\na: 1\n",
    "a: 1\n--- \n",
    "---\n...\n",
    "# only a comment\n",
    "a: 1\r\nb: 2\r\n",
    // Broken text.
    "a: \u{7}\n",
    "a: @b\n",
    "a: b: c\n",
    "a: 'unterminated\n",
    "{a: 1\n",
    "- a\nb: c\n",
    "a: \"\\q\"\n",
    // The types `safe_load` builds.
    "a: !!binary |\n  aGVs\n  bG8=\n",
    "a: !!binary '\u{e9}'\n",
    "a: !!binary '%%%'\n",
    "a: !!set {x, y, x}\n",
    "a: !!omap [x, y]\n",
    "a: !!omap {x: 1}\n",
    "a: !!omap [{x: 1, y: 2}]\n",
    "a: &p !!pairs [x: 1]\nb: *p\n",
];

/// `package_runtime`'s authoring loader: every key a mapping is written with is unique text
/// (a merge key counts as `<<`), checked before its merges apply.
fn runtime_flatten(constructor: &mut yaml::Constructor, node: NodeId) -> Result<(), YamlError> {
    if !constructor.flagged.contains(&node) {
        let NodeKind::Mapping(pairs) = constructor.graph.node(node).kind.clone() else {
            unreachable!("flatten_mapping is called on mappings")
        };
        let mut seen: Vec<String> = Vec::new();
        for (key_node, _) in pairs {
            let key = if constructor.graph.node(key_node).tag == "tag:yaml.org,2002:merge" {
                Value::Str("<<".into())
            } else {
                constructor.construct_object(key_node, false)?
            };
            match key {
                Value::Str(text) if !seen.contains(&text) => seen.push(text),
                _ => {
                    return Err(YamlError::Python {
                        class: "ValueError",
                        message: "Runtime fields must be unique text keys".into(),
                    })
                }
            }
        }
        constructor.flagged.insert(node);
    }
    constructor.base_flatten_mapping(node)
}

/// `ruleset_source`'s loader: unique text field names once merges are applied.
fn source_mapping(
    constructor: &mut yaml::Constructor,
    node: NodeId,
    deep: bool,
) -> Result<Vec<(Value, Value)>, YamlError> {
    constructor.flatten_mapping(node)?;
    let pairs = constructor.construct_pairs(node, deep)?;
    let mut seen = std::collections::HashSet::new();
    for (key, _) in &pairs {
        match key {
            Value::Str(name) if seen.insert(name.clone()) => {}
            _ => {
                return Err(YamlError::Python {
                    class: "ValueError",
                    message: "Ruleset source requires unique text field names".into(),
                })
            }
        }
    }
    Ok(pairs)
}

fn edge_outcome(loaded: Result<yaml::Loaded, YamlError>) -> String {
    match loaded {
        Ok(loaded) => match loaded.to_data() {
            Ok(Some(data)) => serde_json::to_string(&typed(&data)).unwrap(),
            Ok(None) => "empty".into(),
            Err(_) => "recursive".into(),
        },
        Err(error) => format!("{}: {error}", error.class_name()),
    }
}

#[test]
fn decided_edge_cases_keep_their_outcomes() {
    let path = checkout().join("crates/sylvia-base/tests/vectors/yaml_edges.json");
    let mut texts: Vec<String> = EDGES.iter().map(|text| (*text).to_owned()).collect();
    texts.push(format!(
        "{}: 1
",
        "x".repeat(1100)
    ));
    let mut current = Vec::new();
    for text in &texts {
        let load = |loader, hooks| edge_outcome(yaml::load(text, loader, hooks));
        let runtime = Hooks { flatten_mapping: Some(runtime_flatten), ..Hooks::default() };
        let source = Hooks { construct_mapping: Some(source_mapping), ..Hooks::default() };
        let safe = yaml::safe_load(text);
        let dump = match &safe {
            Ok(loaded) => match yaml::safe_dump(loaded) {
                Ok(written) => written,
                Err(error) => format!("{}: {error}", error.class_name()),
            },
            Err(_) => "not read".into(),
        };
        current.push(serde_json::json!({
            "text": text,
            "pure": load(Loader::Pure, Hooks::default()),
            "c": load(Loader::C, Hooks::default()),
            "safe": edge_outcome(safe),
            "runtime": load(Loader::C, runtime),
            "source": load(Loader::Pure, source),
            "dump": dump,
        }));
    }
    let current = Json::Array(current);
    if std::env::var_os("SYLVIA_YAML_CORPUS_WRITE").is_some() {
        std::fs::write(
            &path,
            format!(
                "{}
",
                serde_json::to_string_pretty(&current).unwrap()
            ),
        )
        .unwrap();
        return;
    }
    let recorded: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut differences = Vec::new();
    for (now, then) in current.as_array().unwrap().iter().zip(recorded.as_array().unwrap()) {
        if now != then {
            differences.push(format!(
                "{:?}:
  recorded {then}
  now      {now}",
                now["text"]
            ));
        }
    }
    assert_eq!(current.as_array().unwrap().len(), recorded.as_array().unwrap().len());
    assert!(
        differences.is_empty(),
        "{} edge cases differ:
{}",
        differences.len(),
        differences.join(
            "
"
        )
    );
}
