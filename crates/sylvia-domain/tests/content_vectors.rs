//! Compare sylvia_domain::content with vectors written by the frozen Python reference.
//!
//! Regenerate with `tests/vectors/generate_content_vectors.py` (needs the snapshot's Python).

use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;
use sylvia_domain::content::catalog::definition;
use sylvia_domain::content::pattern::ContentPattern;
use sylvia_domain::content::{get_content_definition, list_content_definitions, validate_content_shape};

fn vectors() -> Json {
    json::loads(include_str!("vectors/content_vectors.json")).expect("vector file is valid JSON")
}

fn step<'v>(node: &'v mut Json, part: &Json) -> &'v mut Json {
    match part {
        Json::String(key) => &mut node[key.as_str()],
        Json::Number(index) => &mut node[index.as_u64().unwrap() as usize],
        other => panic!("bad path part {other}"),
    }
}

/// The generator's `apply(example, edits)`.
fn apply(example: &Json, edits: &[Json]) -> Json {
    let mut document = example.clone();
    for edit in edits {
        let (op, path, value) = (edit[0].as_str().unwrap(), edit[1].as_array().unwrap(), &edit[2]);
        let Some((last, parents)) = path.split_last() else {
            document = value.clone();
            continue;
        };
        let mut parent = &mut document;
        for part in parents {
            parent = step(parent, part);
        }
        match op {
            "set" | "add" => match (parent, last) {
                (Json::Object(map), Json::String(key)) => {
                    map.insert(key.clone(), value.clone());
                }
                (Json::Array(items), Json::Number(index)) => {
                    items[index.as_u64().unwrap() as usize] = value.clone()
                }
                _ => panic!("bad set"),
            },
            "delete" => match (parent, last) {
                (Json::Object(map), Json::String(key)) => {
                    map.shift_remove(key);
                }
                (Json::Array(items), Json::Number(index)) => {
                    items.remove(index.as_u64().unwrap() as usize);
                }
                _ => panic!("bad delete"),
            },
            "repeat" => {
                let target = step(parent, last);
                let first = target[0].clone();
                *target = Json::Array(vec![first; value.as_u64().unwrap() as usize]);
            }
            other => panic!("unknown edit {other}"),
        }
    }
    document
}

#[test]
fn diagnostics_match_python_for_every_definition() {
    let vectors = vectors();
    let mut failures = Vec::new();
    let mut total = 0;
    for entry in vectors["definitions"].as_array().unwrap() {
        let name = entry["name"].as_str().unwrap();
        let example = &definition(name).expect("installed definition").example;
        for case in entry["cases"].as_array().unwrap() {
            total += 1;
            let document = apply(example, case["edits"].as_array().unwrap());
            let actual: Vec<Json> = match validate_content_shape(name, &document, case["file"].as_str()) {
                Ok(()) => Vec::new(),
                Err(error) => error.diagnostics.iter().map(|d| Json::Object(d.as_payload())).collect(),
            };
            let expected = case["diagnostics"].as_array().unwrap();
            if &actual != expected {
                failures.push(format!(
                    "{name} {}: python {}, rust {}",
                    case["edits"],
                    Json::Array(expected.clone()),
                    Json::Array(actual)
                ));
            }
        }
    }
    assert!(total > 3900, "expected the full corpus, got {total}");
    assert!(
        failures.is_empty(),
        "{} of {total} cases differ, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(3)]
    );
}

#[test]
fn patterns_search_like_python() {
    let vectors = vectors();
    let strings: Vec<&str> =
        vectors["pattern_strings"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    let patterns = vectors["patterns"].as_array().unwrap();
    assert_eq!(patterns.len(), 25);
    for case in patterns {
        let source = case["pattern"].as_str().unwrap();
        let pattern = ContentPattern::new(source).unwrap();
        for (text, expected) in strings.iter().zip(case["matches"].as_array().unwrap()) {
            assert_eq!(pattern.search(text), expected.as_bool().unwrap(), "{source:?} on {text:?}");
        }
    }
}

#[test]
fn catalogue_matches_python_bytes() {
    let vectors = vectors();
    let catalogue = &vectors["catalogue"];
    let listed = Json::Array(list_content_definitions().into_iter().map(Json::Object).collect());
    assert_eq!(sha256_hex(json::dumps(&listed, Dump::DEFAULT)), catalogue["list_sha256"].as_str().unwrap());
    let hashes = catalogue["definition_sha256"].as_object().unwrap();
    assert_eq!(hashes.len(), 24);
    // Definitions changed on purpose since Python recorded them (docs/rust-port/differences.md).
    const CHANGED: [(&str, &str, &str); 7] = [
        (
            "campaign_plan",
            "594231a2eae8d3d2f16242c2eebb48ae9117775d845d7d0aa316b1b4c287d89f",
            "a Plan may offer itself to a new player (docs/rust-port/differences/adventures-for-new-players.md)",
        ),
        (
            "character_profile_v2",
            "3f6a516b24eefc1f312a24008d53cb1a73ab208175ea9085753bcde73cf20c93",
            "D233: an imported character's kept original may be 48 MiB (#1192)",
        ),
        (
            "package_runtime",
            "6114fafc3e41eb541a0fae5f19af46598c9c8cfd095bcffefbaba9386a05d575",
            "VD11: a runtime may declare action_guarantees (#291); VD16: the play_effect step (#917); \
             VD18: a runtime may declare character_building (#1158); VD19: state kinds and a parameter's kind (#1152); \
             VD20: a precondition's reason (#1152); \
             VD21: resources and what a tool spends (#1152); VD22: when a payment applies, a list of refills (#1152); \
             VD23: the turn starts (#1152); VD24: a tool may say it costs nothing (#1152); \
             a rule asked first (docs/rust-port/differences/a-rule-can-be-asked-first.md); \
             what characters have (docs/rust-port/differences/features-are-declared-as-data.md); \
             features that are used (docs/rust-port/differences/features-can-be-used.md); \
             a tool may be refused whole, and value_or (docs/rust-port/differences/action-refused-whole.md, \
             formula-never-shown-as-text.md); lookup_all, and lookup described \
             (docs/rust-port/differences/list-gives-a-field-of-every-match.md)",
        ),
        (
            "package_archive",
            "21e98eebaba95869d84c1b2ae63e81c9bae99bc70da3de73c020e5f7771a2050",
            "VD12, VD13, VD14: spell, slot, recipients and direction on a coordinate map (#607, #1089); a panel action may carry a cost or a message; \
             VD20: who has a control, where its choices come from, a participant's entity kind (#1152); \
             a control asks for its picks (docs/rust-port/differences/a-button-asks-for-its-picks.md); \
             a control may replace an older one, and a list says which values belong \
             (docs/rust-port/differences/newer-control-stands-in.md)",
        ),
        (
            "package_draft_record",
            "5f1fd769d85f71588f0c1382b954d0f751634d7c3eeae8476f3cbc3452316ae6",
            "VD12, VD13, VD14: spell, slot, recipients and direction on a coordinate map (#607, #1089); a panel action may carry a cost or a message; \
             VD20: who has a control, where its choices come from, a participant's entity kind (#1152); \
             a control asks for its picks (docs/rust-port/differences/a-button-asks-for-its-picks.md); \
             a control may replace an older one, and a list says which values belong \
             (docs/rust-port/differences/newer-control-stands-in.md)",
        ),
        (
            "panel_declaration",
            "33410593bc7dffb80617ab2a230550ebf34aa516e3fb51bb851f2069d4bbd217",
            "VD12, VD13, VD14: spell, slot, recipients and direction on a coordinate map (#607, #1089); a panel action may carry a cost or a message; \
             VD20: who has a control, where its choices come from (#1152); \
             a control asks for its picks (docs/rust-port/differences/a-button-asks-for-its-picks.md); \
             a control may replace an older one, and a list says which values belong \
             (docs/rust-port/differences/newer-control-stands-in.md)",
        ),
        (
            "ruleset_source",
            "eb0f225a08d4b2ac27709d58eff574b6765549f31e7c6779a719020c2c22dc07",
            "VD12, VD13, VD14: spell, slot, recipients and direction on a coordinate map (#607, #1089); a panel action may carry a cost or a message; \
             VD16: the play_effect step (#917); VD17: the effects section (#917); VD19: state kinds and a parameter's kind (#1152); \
             VD20: who has a control, where its choices come from, a participant's entity kind (#1152); \
             VD21: resources and what a tool spends (#1152); VD22: when a payment applies, a list of refills (#1152); \
             VD23: a source may declare the action guarantees, among them the turn starts (#1152); \
             VD24: a tool may say it costs nothing (#1152); \
             what a version changes for the player (docs/rust-port/differences/update-says-what-changes.md); \
             a rule asked first (docs/rust-port/differences/a-rule-can-be-asked-first.md); \
             a control asks for its picks (docs/rust-port/differences/a-button-asks-for-its-picks.md); \
             what characters have (docs/rust-port/differences/features-are-declared-as-data.md); \
             features that are used (docs/rust-port/differences/features-can-be-used.md); \
             a tool may be refused whole (docs/rust-port/differences/action-refused-whole.md); \
             values a version corrects on shipped characters (docs/rust-port/differences/update-corrects-shipped-characters.md); \
             a control may replace an older one, and a list says which values belong \
             (docs/rust-port/differences/newer-control-stands-in.md)",
        ),
    ];
    for (name, expected) in hashes {
        let full = Json::Object(get_content_definition(name).unwrap());
        let expected = CHANGED
            .iter()
            .find(|(changed, _, _)| changed == name)
            .map_or_else(|| expected.as_str().unwrap(), |(_, now, _)| *now);
        assert_eq!(sha256_hex(json::dumps(&full, Dump::DEFAULT)), expected, "{name}");
    }
    assert_eq!(get_content_definition("nope").unwrap_err().to_string(), "Unknown content definition");
}
