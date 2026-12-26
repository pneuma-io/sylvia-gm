//! Compare sylvia_app::plan_spatial_admission and plan_network_admission with 0.4.1's recorded
//! answers.

use serde_json::json;
use sylvia_app::plan_network_admission::validate_plan_networks;
use sylvia_app::plan_spatial_admission::{plan_spatial_warnings, validate_plan_spatial_scenes};
use sylvia_base::{json, Json};
use sylvia_domain::package_library::{manifest_from_record, SurfaceDeclaration};
use sylvia_domain::{DomainError, DomainResult};

fn vectors() -> Json {
    json::loads(include_str!("vectors/plan_admission_vectors.json")).expect("vector file is valid JSON")
}

fn repository_json(path: &str) -> Json {
    let full = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    json::loads(&std::fs::read_to_string(&full).unwrap_or_else(|error| panic!("{full}: {error}"))).unwrap()
}

/// The generator's `apply(document, edits)`.
fn apply(document: &mut Json, edits: &[Json]) {
    for edit in edits {
        let (op, path, value) = (edit[0].as_str().unwrap(), edit[1].as_array().unwrap(), edit[2].clone());
        let (last, parents) = path.split_last().unwrap();
        let parent = parents.iter().fold(&mut *document, |node, part| match part {
            Json::String(key) => &mut node[key.as_str()],
            index => &mut node[index.as_u64().unwrap() as usize],
        });
        match (op, last) {
            ("delete", Json::String(key)) => {
                parent.as_object_mut().unwrap().shift_remove(key.as_str());
            }
            ("delete", index) => {
                parent.as_array_mut().unwrap().remove(index.as_u64().unwrap() as usize);
            }
            (_, Json::String(key)) => {
                parent.as_object_mut().unwrap().insert(key.clone(), value);
            }
            (_, index) => parent[index.as_u64().unwrap() as usize] = value,
        }
    }
}

fn spec(surface: &SurfaceDeclaration) -> Json {
    json!({
        "identity": surface.identity,
        "capability": surface.capability,
        "renderer": surface.renderer,
        "source": surface.source.clone().map(Json::Object),
    })
}

fn surfaces(specs: &Json) -> Vec<SurfaceDeclaration> {
    specs
        .as_array()
        .unwrap()
        .iter()
        .map(|item| SurfaceDeclaration {
            renderer: item["renderer"].as_str().map(str::to_owned),
            source: item["source"].as_object().cloned(),
            ..SurfaceDeclaration::plain(
                item["identity"].as_str().unwrap().into(),
                item["capability"].as_str().unwrap().into(),
            )
        })
        .collect()
}

fn observed<T: Into<Json>>(result: DomainResult<T>) -> Json {
    match result {
        Ok(value) => match value.into() {
            Json::Null => json!(["ok"]),
            value => json!(["ok", value]),
        },
        Err(error @ DomainError::Diagnosed { .. }) | Err(error @ DomainError::Rejected { .. }) => json!([
            error.python_class(),
            error.message(),
            error.diagnostics().iter().map(|d| Json::Object(d.as_payload())).collect::<Vec<_>>()
        ]),
        Err(error) => json!([error.python_class(), error.message(), []]),
    }
}

#[test]
fn plan_spatial_and_network_admission_match_python() {
    let vectors = vectors();
    let srd = manifest_from_record(&repository_json(vectors["srd"].as_str().unwrap()), Some(4)).unwrap();
    let mut srd_specs: Vec<Json> = srd.ui_surfaces.iter().map(spec).collect();
    // Compare every original field, including all the spell schools in the old record.
    // The current panels additionally describe the expanded roster and how to cast it.
    let recorded = vectors["surfaces"]["srd"].as_array().unwrap();
    let catalogue = repository_json("rulesets/srd-lite/content/spell-catalogue.json");
    let spells = catalogue["profiles"].as_array().unwrap();
    assert_eq!(spells.len(), 117);
    for (item, old) in srd_specs.iter_mut().zip(recorded) {
        let id = item["identity"].as_str().unwrap().to_owned();
        let Some(fields) = item["source"]["fields"].as_object_mut() else { continue };
        if id == "srd-coordinate-map" {
            fields.shift_remove("castable_spells");
        }
        // An item the record never named is newer than it. So is a name that says where the count goes,
        // or is such a name with its number filled in. Every other name is as it was.
        if let Some(original) = old["source"]["fields"].get("item_names") {
            let names = fields["item_names"]["value"].as_object_mut().unwrap();
            let patterns: Vec<(String, String)> = names
                .values()
                .filter_map(|name| name.as_str()?.split_once("{count}"))
                .map(|(before, after)| (before.to_owned(), after.to_owned()))
                .collect();
            assert!(names.values().all(|name| name.as_str().is_some_and(|name| !name.trim().is_empty())));
            names.retain(|item, _| original["value"].get(item).is_some());
            let is_counted = |name: &str| {
                patterns.iter().any(|(before, after)| {
                    let count =
                        name.strip_prefix(before.as_str()).and_then(|rest| rest.strip_suffix(after.as_str()));
                    count.is_some_and(|count| {
                        count == "{count}" || (!count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()))
                    })
                })
            };
            let counted: Vec<String> = names
                .iter()
                .filter(|(_, name)| name.as_str().is_some_and(is_counted))
                .map(|(item, _)| item.clone())
                .collect();
            for item in counted {
                names[&item] = original["value"][&item].clone();
            }
        }
        // The marks of a magic weapon, and a weapon's name in separate words, are newer than the record.
        if old["source"]["fields"].get("equipment").is_some() {
            let table = fields["equipment"]["value"].as_object_mut().unwrap();
            let marks = table.shift_remove("weapon_marks").unwrap();
            assert_eq!(marks, json!(["+1", "+2", "+3"]));
            for weapon in table["weapons"].as_array_mut().unwrap() {
                let weapon = weapon.as_object_mut().unwrap();
                // A Lance can be held in both hands, which the record didn't let it.
                if weapon["id"] == "lance" {
                    assert_eq!(weapon.insert("versatile".into(), json!(false)), Some(json!(true)));
                }
                let Some(words) = weapon.shift_remove("words") else { continue };
                let words = words.as_str().unwrap().split(' ').collect::<Vec<_>>();
                assert!(words.len() > 1 && words.concat() == weapon["id"], "{words:?}");
            }
        }
        if let Some(original) = old["source"]["fields"].get("spell_categories") {
            let times = fields.shift_remove("spell_casting_times").unwrap();
            let summaries = fields.shift_remove("spell_summaries");
            let categories = fields.get_mut("spell_categories").unwrap()["value"].as_object_mut().unwrap();
            assert_eq!(summaries.is_some(), id == "dnd-character");
            assert_eq!(categories.len(), spells.len());
            assert_eq!(times["value"].as_object().unwrap().len(), spells.len());
            for spell in spells {
                let key = spell["identity"].as_str().unwrap();
                assert!(categories[key].as_str().is_some_and(|school| !school.is_empty()), "{key}");
                assert!(times["value"][key].as_str().is_some_and(|time| !time.is_empty()), "{key}");
                if let Some(summary) = &summaries {
                    assert!(
                        summary["value"][key].as_str().is_some_and(|text| !text.trim().is_empty()),
                        "{key}"
                    );
                }
            }
            categories.retain(|key, _| original["value"].get(key).is_some());
        }
    }
    assert_eq!(
        Json::Array(srd_specs),
        vectors["surfaces"]["srd"],
        "the Rust manifest gives Python's SRD surfaces"
    );
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 1000);
    let mut failures = Vec::new();
    for case in cases {
        let mut payload = match case["plan"].as_str() {
            Some(path) => repository_json(path),
            None => vectors["payloads"][case["payload"].as_str().unwrap()].clone(),
        };
        apply(&mut payload, vectors["setups"][case["setup"].as_str().unwrap()].as_array().unwrap());
        apply(&mut payload, case["edits"].as_array().unwrap());
        let before = payload.clone();
        let payload_map = payload.as_object().unwrap();
        let declared = surfaces(&vectors["surfaces"][case["surfaces"].as_str().unwrap()]);
        let actual = [
            ("spatial", observed(validate_plan_spatial_scenes(payload_map, &declared).map(|()| Json::Null))),
            ("network", observed(validate_plan_networks(payload_map, &declared).map(|()| Json::Null))),
            (
                "warnings",
                observed(
                    plan_spatial_warnings(payload_map, &declared)
                        .map(|warnings| Json::Array(warnings.into_iter().map(Json::Object).collect())),
                ),
            ),
        ];
        assert_eq!(payload, before);
        for (name, actual) in actual {
            if actual != case[name] {
                failures.push(format!(
                    "{} {} {} {name}: python {}, rust {actual}",
                    case["plan"], case["surfaces"], case["edits"], case[name]
                ));
            }
        }
    }
    let shown: Vec<String> = failures.iter().take(6).map(|f| f.chars().take(900).collect()).collect();
    assert!(failures.is_empty(), "{} of {} differ: {:#?}", failures.len(), cases.len() * 3, shown);
}
