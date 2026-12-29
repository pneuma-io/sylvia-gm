//! The spatial effects: map mutations and spatial queries.

use crate::error::EngineResult;
use crate::ruleset::data_ops::{contains, in_str_keys, in_str_set, keys_equal, keys_except};
use sylvia_base::yaml::Data;

use super::common::*;

pub(super) fn validate_spatial_mutation_effect(
    tool_name: &str,
    effect: &Data,
    body: &Data,
    path: &str,
) -> EngineResult<Errors> {
    let label = format!("Tool '{tool_name}': {path} spatial_mutation");
    let mut errors = Errors::new();
    let (Data::Dict(body_pairs), Data::Dict(effect_pairs)) = (body, effect) else { unreachable!() };
    if !keys_equal(body_pairs, &["scene", "map_id", "expected_revision", "target", "patch"]) {
        errors.push(format!("{label} uses an invalid closed body"));
    }
    if !keys_except(effect_pairs, &["spatial_mutation", "store_as", "condition"]).is_empty() {
        errors.push(format!("{label} effect contains unsupported fields"));
    }
    if !text(body.get_str("scene")).is_some_and(is_state_path) {
        errors.push(format!("{label} scene must be a package-owned state path"));
    }
    if !text(body.get_str("map_id")).is_some_and(|t| !t.is_empty()) {
        errors.push(format!("{label} map_id must be text or a context template"));
    }
    let revision = body.get_str("expected_revision");
    if !int_or_template(revision) || matches!(revision, Some(Data::Bool(_))) {
        errors.push(format!("{label} expected_revision must be an integer or context template"));
    }
    if !text(effect.get_str("store_as")).is_some_and(is_private_identifier) {
        errors.push(format!("{label} requires a private store_as"));
    }
    let target = body.get_str("target").cloned().unwrap_or(Data::None);
    let Data::Dict(target_pairs) = &target else {
        errors.push(format!("{label} target is invalid"));
        return Ok(errors);
    };
    if !keys_equal(target_pairs, &["kind", "id"]) {
        errors.push(format!("{label} target is invalid"));
        return Ok(errors);
    }
    let kind = target.get_str("kind").cloned().unwrap_or(Data::None);
    let allowed: &[&str] = if in_str_keys(&kind, &["geometry"]) {
        &["volume", "active", "movement", "occupies_cells", "visibility", "metadata"]
    } else if in_str_keys(&kind, &["entity"]) {
        &["position", "footprint", "height", "facing", "active", "movement", "visibility", "metadata"]
    } else {
        errors.push(format!("{label} target kind is invalid"));
        return Ok(errors);
    };
    if !text(target.get_str("id")).is_some_and(|t| !t.is_empty()) {
        errors.push(format!("{label} target id must be text or a context template"));
    }
    let patch_ok = matches!(body.get_str("patch"), Some(Data::Dict(patch)) if !patch.is_empty() && keys_except(patch, allowed).is_empty());
    if !patch_ok {
        errors.push(format!("{label} patch uses unsupported fields"));
    }
    Ok(errors)
}

fn spatial_query_fields(operation: &str) -> Option<&'static [&'static str]> {
    Some(match operation {
        "circle_route" => &[
            "map_id",
            "moving_entity_id",
            "destination",
            "moving_radius",
            "circles",
            "metadata_filter",
            "max_tests",
            "edge_costs",
            "thorough",
        ],
        "circle_overlap" => &[
            "map_id",
            "moving_entity_id",
            "fixed_entity_id",
            "destination",
            "moving_radius",
            "fixed_radius",
            "origin",
        ],
        "body_proximity" => &[
            "map_id",
            "moving_entity_id",
            "fixed_entity_id",
            "destination",
            "radius",
            "points",
            "start",
            "moving_radius",
            "fixed_radius",
        ],
        "sweep" => &[
            "map_id",
            "moving_entity_id",
            "destination",
            "include_entities",
            "exclude_entity_ids",
            "metadata_filter",
            "start",
        ],
        "placement" => &[
            "map_id",
            "moving_entity_id",
            "origin",
            "exclude_entity_ids",
            "metadata_filter",
            "max_candidates",
            "containing_zone_id",
            "reference_face",
            "lattice",
        ],
        "ray" => &["map_id", "origin", "destination", "include", "max_intersections"],
        "exposure" => &["map_id", "observer", "target", "samples", "include", "metadata_filter"],
        "path" => &[
            "map_id",
            "start",
            "goal",
            "away_from",
            "max_cost",
            "never_nearer",
            "moving_radius",
            "circles",
            "exclude_entity_ids",
            "allow_diagonal",
            "corner_policy",
            "include_entities",
            "moving_entity_id",
            "metadata_filter",
            "max_steps",
        ],
        "crossed_zones" => &["map_id", "path", "max_crossings"],
        "crossed_terrain" => &["map_id", "start", "end"],
        "area" => &["map_id", "shape", "shapes", "circles", "include", "max_results"],
        _ => return None,
    })
}

/// One of an area query's shapes: a literal object whose values may be templates.
fn area_shape(errors: &mut Errors, label: &str, shape: &Data) {
    let fields: &[(&str, &[&str])] = &[
        ("box", &["kind", "min", "max"]),
        ("cylinder", &["kind", "center", "radius", "height"]),
        ("sphere", &["kind", "center", "radius"]),
        ("cone", &["kind", "apex", "direction", "length", "radius"]),
        ("prism", &["kind", "origin", "direction", "up", "length", "width", "height"]),
    ];
    let kind = text(shape.get_str("kind")).filter(|_| matches!(shape, Data::Dict(_)));
    let entry = kind.and_then(|kind| fields.iter().find(|(name, _)| *name == kind));
    let s = |name: &str| shape.get_str(name);
    match (shape, entry) {
        (Data::Dict(pairs), Some((kind, names))) => {
            if !keys_equal(pairs, names) {
                errors.push(format!("{label} area shape uses invalid fields"));
            } else {
                let invalid = match *kind {
                    "box" => (!coordinate(s("min"), 3, false) || !coordinate(s("max"), 3, false))
                        .then_some("area box coordinates are invalid"),
                    "cylinder" => (!coordinate(s("center"), 3, false)
                        || !positive_number_or_template(s("radius"))
                        || !positive_number_or_template(s("height")))
                    .then_some("area cylinder values are invalid"),
                    "sphere" => (!coordinate(s("center"), 3, false)
                        || !positive_number_or_template(s("radius")))
                    .then_some("area sphere values are invalid"),
                    "cone" => (!coordinate(s("apex"), 3, false)
                        || !coordinate(s("direction"), 3, false)
                        || !positive_number_or_template(s("length"))
                        || !positive_number_or_template(s("radius")))
                    .then_some("area cone values are invalid"),
                    _ => (!["origin", "direction", "up"].iter().all(|f| coordinate(s(f), 3, false))
                        || !["length", "width", "height"].iter().all(|f| positive_number_or_template(s(f))))
                    .then_some("area prism values are invalid"),
                };
                if let Some(message) = invalid {
                    errors.push(format!("{label} {message}"));
                }
            }
        }
        _ => errors.push(format!("{label} area shape is invalid")),
    }
}

fn spatial_include(errors: &mut Errors, label: &str, value: Option<&Data>, allowed: &[&str]) {
    if template(value) {
        return;
    }
    let ok = match value {
        Some(Data::List(items)) if !items.is_empty() => {
            let texts: Option<Vec<&str>> =
                items.iter().map(|item| text(Some(item)).filter(|t| allowed.contains(t))).collect();
            texts.is_some_and(|texts| {
                let mut unique = texts.clone();
                unique.sort_unstable();
                unique.dedup();
                unique.len() == texts.len()
            })
        }
        _ => false,
    };
    if !ok {
        errors.push(format!("{label} include list is invalid"));
    }
}

fn spatial_limit(
    errors: &mut Errors,
    label: &str,
    value: Option<&Data>,
    field: &str,
    minimum: i64,
    maximum: i64,
) {
    if template(value) {
        return;
    }
    if !matches!(value, Some(Data::Int(n)) if (minimum..=maximum).contains(n)) {
        errors.push(format!("{label} {field} is outside bounds"));
    }
}

/// A placement's `lattice`: a template, or the closed object its admission reads.
fn lattice_ok(lattice: &Data) -> bool {
    if template(Some(lattice)) {
        return true;
    }
    let Data::Dict(pairs) = lattice else { return false };
    let mut expected = vec!["step", "offset", "width", "reach", "taken"];
    expected.extend(
        ["toward", "surface", "height", "without_geometry", "from_inside"]
            .iter()
            .filter(|name| contains(pairs, name)),
    );
    let part = |name: &str| lattice.get_str(name);
    keys_equal(pairs, &expected)
        && ["step", "width"].iter().all(|name| positive_number_or_template(part(name)))
        && (positive_number_or_template(part("reach")) || part("reach").and_then(finite_number) == Some(0.0))
        && coordinate(part("offset"), 2, false)
        && (part("toward").is_none() || coordinate(part("toward"), 2, false))
        && part("surface").is_none_or(metadata_filter_ok)
        && (part("from_inside").is_none() || bool_or_template(part("from_inside")))
        && (part("height").is_none() || positive_number_or_template(part("height")))
        && part("without_geometry")
            .is_none_or(|ids| template(Some(ids)) || matches!(ids, Data::List(ids) if ids.len() <= 64))
        && (template(part("taken"))
            || matches!(part("taken"), Some(Data::List(rows)) if rows.len() <= 64
                && rows.iter().all(|row| matches!(row, Data::Dict(pairs) if keys_equal(pairs, &["entity_id", "width"])))))
}

fn text_nonempty(value: Option<&Data>) -> bool {
    text(value).is_some_and(|t| !t.is_empty())
}

/// `exclude_entity_ids`: at most 64 ids, or a template.
fn excluded_ok(excluded: Option<&Data>) -> bool {
    template(excluded)
        || matches!(excluded, Some(Data::List(items)) if items.len() <= 64 && items.iter().all(|item| matches!(item, Data::Str(_))))
}

/// `moving_radius` and `circles`: the mover's own space and other creatures' spaces.
fn occupied_spaces(errors: &mut Errors, label: &str, radius: Option<&Data>, circles: Option<&Data>) {
    if !template(radius) && !radius.and_then(finite_number).is_some_and(|r| r > 0.0) {
        errors.push(format!("{label} moving_radius must be positive or a template"));
    }
    let circles_ok = template(circles)
        || matches!(circles, Some(Data::List(rows)) if rows.len() <= 64 && rows.iter().all(|row| matches!(row, Data::Dict(pairs) if keys_equal(pairs, &["entity_id", "radius", "blocking"]))));
    if !circles_ok {
        errors.push(format!("{label} circles must be a bounded list or a template"));
    }
}

#[expect(clippy::too_many_lines, reason = "one sequence of steps, not yet split into smaller functions")]
pub(super) fn validate_spatial_query_effect(
    tool_name: &str,
    effect: &Data,
    body: &Data,
    path: &str,
) -> EngineResult<Errors> {
    let label = format!("Tool '{tool_name}': {path} spatial_query");
    let mut errors = Errors::new();
    let (Data::Dict(body_pairs), Data::Dict(effect_pairs)) = (body, effect) else { unreachable!() };
    let operation = text(body.get_str("operation"));
    let fields = operation.and_then(spatial_query_fields);
    let expected_body: Vec<&str> = match (operation, fields) {
        (Some("snapshot"), _) => vec!["scene", "operation"],
        (Some(_), Some(_)) => {
            let mut expected = vec!["scene", "operation", "query"];
            if contains(body_pairs, "snapshot") {
                expected.push("snapshot");
            }
            expected
        }
        _ => {
            errors.push(format!("{label} operation is invalid"));
            return Ok(errors);
        }
    };
    let operation = operation.expect("checked");
    if !keys_equal(body_pairs, &expected_body) {
        errors.push(format!("{label} uses an invalid closed body"));
    }
    if !keys_except(effect_pairs, &["spatial_query", "store_as", "condition"]).is_empty() {
        errors.push(format!("{label} effect contains unsupported fields"));
    }
    if !text(body.get_str("scene")).is_some_and(is_state_path) {
        errors.push(format!("{label} scene must be a package-owned state path"));
    }
    if !text(effect.get_str("store_as")).is_some_and(is_private_identifier) {
        errors.push(format!("{label} requires a private store_as"));
    }
    if operation == "snapshot" {
        return Ok(errors);
    }
    if let Some(snapshot) = body.get_str("snapshot").filter(|v| !matches!(v, Data::None)) {
        if !template(Some(snapshot)) {
            errors.push(format!("{label} snapshot must reference private execution context"));
        }
    }
    let query = body.get_str("query").cloned().unwrap_or(Data::None);
    let Data::Dict(query_pairs) = &query else {
        errors.push(format!("{label} query must be an object"));
        return Ok(errors);
    };
    let mut expected: Vec<&str> = fields.expect("checked").to_vec();
    let drop = |expected: &mut Vec<&str>, name: &str| expected.retain(|field| *field != name);
    if operation == "circle_overlap" && !contains(query_pairs, "origin") {
        drop(&mut expected, "origin");
    }
    if operation == "body_proximity" {
        for name in ["points", "start", "moving_radius", "fixed_radius"] {
            if !contains(query_pairs, name) {
                drop(&mut expected, name);
            }
        }
    }
    if operation == "area" {
        drop(&mut expected, if contains(query_pairs, "shapes") { "shape" } else { "shapes" });
        if !contains(query_pairs, "circles") {
            drop(&mut expected, "circles");
        }
    }
    if operation == "circle_route" {
        for name in ["edge_costs", "thorough"] {
            if !contains(query_pairs, name) {
                drop(&mut expected, name);
            }
        }
    }
    if operation == "path" {
        if !contains(query_pairs, "moving_entity_id") {
            drop(&mut expected, "moving_entity_id");
        }
        // A goal, or as far from a point as so much movement allows.
        let flees = contains(query_pairs, "away_from");
        for name in if flees { &["goal"][..] } else { &["away_from", "max_cost"] } {
            drop(&mut expected, name);
        }
        for name in ["never_nearer", "exclude_entity_ids"] {
            if !(flees && contains(query_pairs, name)) {
                drop(&mut expected, name);
            }
        }
        if !(flees && contains(query_pairs, "circles") && contains(query_pairs, "moving_entity_id")) {
            drop(&mut expected, "moving_radius");
            drop(&mut expected, "circles");
        }
    }
    if matches!(operation, "path" | "exposure") && !contains(query_pairs, "metadata_filter") {
        drop(&mut expected, "metadata_filter");
    }
    if operation == "sweep" {
        for name in ["metadata_filter", "exclude_entity_ids", "start"] {
            if !contains(query_pairs, name) {
                drop(&mut expected, name);
            }
        }
    }
    if operation == "placement" {
        for name in ["containing_zone_id", "reference_face", "lattice"] {
            if !contains(query_pairs, name) {
                drop(&mut expected, name);
            }
        }
    }
    if !keys_equal(query_pairs, &expected) {
        errors.push(format!("{label} {operation} query uses invalid fields"));
        return Ok(errors);
    }
    let q = |name: &str| query.get_str(name);
    if !text_nonempty(q("map_id")) {
        errors.push(format!("{label} map_id must be text or a context template"));
    }
    match operation {
        "ray" => {
            for name in ["origin", "destination"] {
                if !coordinate(q(name), 3, false) {
                    errors.push(format!("{label} {name} must be a three-coordinate value"));
                }
            }
            spatial_include(&mut errors, &label, q("include"), &["geometry", "entities"]);
            spatial_limit(&mut errors, &label, q("max_intersections"), "max_intersections", 1, 1024);
        }
        "exposure" => {
            match q("observer") {
                Some(observer @ Data::Dict(pairs)) if keys_equal(pairs, &["point"]) => {
                    if !coordinate(observer.get_str("point"), 3, false) {
                        errors.push(format!("{label} observer point must contain three coordinates"));
                    }
                }
                _ => errors.push(format!("{label} observer is invalid")),
            }
            let target_ok = matches!(q("target"), Some(target @ Data::Dict(pairs)) if keys_equal(pairs, &["entity_id"]) && matches!(target.get_str("entity_id"), Some(Data::Str(_))));
            if !target_ok {
                errors.push(format!("{label} target is invalid"));
            }
            match q("samples") {
                Some(samples @ Data::Dict(pairs)) if keys_equal(pairs, &["horizontal", "vertical"]) => {
                    spatial_limit(
                        &mut errors,
                        &label,
                        samples.get_str("horizontal"),
                        "horizontal samples",
                        1,
                        9,
                    );
                    spatial_limit(&mut errors, &label, samples.get_str("vertical"), "vertical samples", 1, 9);
                }
                _ => errors.push(format!("{label} samples are invalid")),
            }
            spatial_include(&mut errors, &label, q("include"), &["geometry", "entities"]);
            if let Some(selector) = q("metadata_filter").filter(|v| !matches!(v, Data::None)) {
                if !metadata_filter_ok(selector) {
                    errors.push(format!("{label} metadata filter is invalid"));
                }
            }
        }
        "circle_route" => {
            if !coordinate(q("destination"), 3, false) {
                errors.push(format!("{label} destination must contain three coordinates"));
            }
            if !text_nonempty(q("moving_entity_id")) {
                errors.push(format!("{label} moving_entity_id must be text or a template"));
            }
            occupied_spaces(&mut errors, &label, q("moving_radius"), q("circles"));
            if !matches!(q("metadata_filter"), Some(Data::Dict(pairs)) if keys_equal(pairs, &["key", "value", "missing_matches"]))
            {
                errors.push(format!("{label} metadata filter is invalid"));
            }
            let no_costs = Data::List(Vec::new());
            let edge_costs = q("edge_costs").unwrap_or(&no_costs);
            let costs_ok = template(Some(edge_costs))
                || matches!(edge_costs, Data::List(rows) if rows.len() <= 16384 && rows.iter().all(|row| matches!(row, Data::Dict(pairs) if keys_equal(pairs, &["start", "end", "cost"]))));
            if !costs_ok {
                errors.push(format!("{label} edge_costs must be a bounded list or a template"));
            }
            spatial_limit(&mut errors, &label, q("max_tests"), "max_tests", 1, 16384);
            if contains(query_pairs, "thorough") && !matches!(q("thorough"), Some(Data::Bool(_))) {
                errors.push(format!("{label} thorough must be true or false"));
            }
        }
        "body_proximity" | "circle_overlap" => {
            for name in ["origin", "start"] {
                if contains(query_pairs, name) && !coordinate(q(name), 3, false) {
                    errors.push(format!("{label} {name} must contain three coordinates"));
                }
            }
            if !coordinate(q("destination"), 3, false) {
                errors.push(format!("{label} destination must contain three coordinates"));
            }
            for name in ["moving_entity_id", "fixed_entity_id"] {
                if !text_nonempty(q(name)) {
                    errors.push(format!("{label} {name} must be text or a template"));
                }
            }
            if contains(query_pairs, "points") && !matches!(q("points"), Some(Data::Bool(_))) {
                errors.push(format!("{label} points must be true or false"));
            }
            for name in ["radius", "moving_radius", "fixed_radius"] {
                if !expected.contains(&name) {
                    continue;
                }
                let radius = q(name);
                let ok = template(radius)
                    || radius.and_then(finite_number).is_some_and(|r| {
                        if name == "radius" {
                            r >= 0.0
                        } else {
                            r > 0.0
                        }
                    });
                if !ok {
                    errors.push(format!("{label} {name} must be a finite valid radius or a template"));
                }
            }
        }
        "crossed_terrain" => {
            for name in ["start", "end"] {
                if !coordinate(q(name), 3, false) {
                    errors.push(format!("{label} {name} must contain three coordinates"));
                }
            }
        }
        "sweep" => {
            if !coordinate(q("destination"), 3, false) {
                errors.push(format!("{label} destination must contain three coordinates"));
            }
            if contains(query_pairs, "start") && !coordinate(q("start"), 3, false) {
                errors.push(format!("{label} start must contain three coordinates"));
            }
            if !text_nonempty(q("moving_entity_id")) {
                errors.push(format!("{label} moving_entity_id must be text or a template"));
            }
            if !bool_or_template(q("include_entities")) {
                errors.push(format!("{label} include_entities must be boolean"));
            }
            let none_excluded = Data::List(Vec::new());
            let excluded = q("exclude_entity_ids").unwrap_or(&none_excluded);
            let excluded_ok = template(Some(excluded))
                || matches!(excluded, Data::List(items) if items.len() <= 64 && items.iter().all(|item| matches!(item, Data::Str(_))));
            if !excluded_ok {
                errors.push(format!("{label} excluded entities are invalid"));
            }
            if let Some(selector) = q("metadata_filter").filter(|v| !matches!(v, Data::None)) {
                if !metadata_filter_ok(selector) {
                    errors.push(format!("{label} metadata filter is invalid"));
                }
            }
        }
        "placement" => {
            if contains(query_pairs, "reference_face") {
                let reference = q("reference_face").expect("present");
                match reference {
                    Data::Dict(pairs) if keys_equal(pairs, &["target", "face"]) => {
                        let target = reference.get_str("target").expect("present");
                        let target_ok = matches!(target, Data::Dict(pairs) if keys_equal(pairs, &["kind", "id"]))
                            && matches!(target.get_str("kind"), Some(Data::Str(kind)) if kind == "geometry" || kind == "entity")
                            && text_nonempty(target.get_str("id"));
                        if !target_ok {
                            errors.push(format!("{label} reference_face target is invalid"));
                        }
                        let face_ok = match reference.get_str("face") {
                            Some(Data::Str(face)) => {
                                ["east", "west", "north", "south", "up", "down"].contains(&face.as_str())
                                    || is_spatial_template(face)
                            }
                            _ => false,
                        };
                        if !face_ok {
                            errors.push(format!("{label} reference_face face is invalid"));
                        }
                    }
                    _ => errors.push(format!("{label} reference_face is invalid")),
                }
            }
            if q("lattice").is_some_and(|lattice| !lattice_ok(lattice)) {
                errors.push(format!("{label} lattice is invalid"));
            }
            if contains(query_pairs, "containing_zone_id") && !text_nonempty(q("containing_zone_id")) {
                errors.push(format!("{label} containing_zone_id must be text or a template"));
            }
            if !coordinate(q("origin"), 3, false) {
                errors.push(format!("{label} origin must contain three coordinates"));
            }
            if !matches!(q("moving_entity_id"), Some(Data::Str(_))) {
                errors.push(format!("{label} moving_entity_id must be text or a template"));
            }
            if !excluded_ok(q("exclude_entity_ids")) {
                errors.push(format!("{label} excluded entities are invalid"));
            }
            if !q("metadata_filter").is_some_and(metadata_filter_ok) {
                errors.push(format!("{label} metadata filter is invalid"));
            }
            spatial_limit(&mut errors, &label, q("max_candidates"), "max_candidates", 1, 100_000);
        }
        "path" => {
            if let Some(selector) = q("metadata_filter").filter(|v| !matches!(v, Data::None)) {
                if !metadata_filter_ok(selector) {
                    errors.push(format!("{label} metadata filter is invalid"));
                }
            }
            let flees = q("away_from").is_some();
            for name in if flees { &["start"][..] } else { &["start", "goal"] } {
                if !coordinate(q(name), 2, true) {
                    errors.push(format!("{label} {name} must be a two-cell value"));
                }
            }
            if flees {
                if !coordinate(q("away_from"), 2, false) {
                    errors.push(format!("{label} away_from must be a point, [x, y]"));
                }
                let cost = q("max_cost");
                if !template(cost) && !cost.and_then(finite_number).is_some_and(|cost| cost >= 0.0) {
                    errors.push(format!("{label} max_cost must be a number of cells, 0 or more"));
                }
                if q("never_nearer").is_some() && !bool_or_template(q("never_nearer")) {
                    errors.push(format!("{label} never_nearer must be boolean"));
                }
                if q("exclude_entity_ids").is_some() && !excluded_ok(q("exclude_entity_ids")) {
                    errors.push(format!("{label} excluded entities are invalid"));
                }
                if q("circles").is_some() {
                    occupied_spaces(&mut errors, &label, q("moving_radius"), q("circles"));
                }
            }
            if !bool_or_template(q("allow_diagonal")) {
                errors.push(format!("{label} allow_diagonal must be boolean"));
            }
            let corner = q("corner_policy").cloned().unwrap_or(Data::None);
            if !in_str_set(&corner, &["allow_cutting", "forbid_cutting"]) && !template(Some(&corner)) {
                errors.push(format!("{label} corner_policy is invalid"));
            }
            if !bool_or_template(q("include_entities")) {
                errors.push(format!("{label} include_entities must be boolean"));
            }
            if let Some(moving) = q("moving_entity_id").filter(|v| !matches!(v, Data::None)) {
                if !text_nonempty(Some(moving)) {
                    errors.push(format!("{label} moving_entity_id must be text or a context template"));
                }
            }
            spatial_limit(&mut errors, &label, q("max_steps"), "max_steps", 1, 4_000_000);
        }
        "crossed_zones" => {
            let path_valid = match q("path") {
                Some(Data::Str(text)) => is_spatial_template(text),
                Some(Data::List(points)) => {
                    (2..=256).contains(&points.len())
                        && points.iter().all(|point| coordinate(Some(point), 3, false))
                }
                _ => false,
            };
            if !path_valid {
                errors.push(format!("{label} path must contain 2 to 256 points"));
            }
            spatial_limit(&mut errors, &label, q("max_crossings"), "max_crossings", 1, 4096);
        }
        _ => {
            match q("shapes") {
                Some(Data::List(shapes)) if (1..=64).contains(&shapes.len()) => {
                    shapes.iter().for_each(|shape| area_shape(&mut errors, &label, shape));
                }
                Some(shapes) if template(Some(shapes)) => {}
                Some(_) => errors.push(format!("{label} area shapes must be a bounded list or a template")),
                None => area_shape(&mut errors, &label, q("shape").unwrap_or(&Data::None)),
            }
            let circle_ok = |row: &Data| {
                let Data::Dict(pairs) = row else { return false };
                let mut fields = vec!["entity_id", "radius"];
                fields.extend(["start", "destination"].iter().filter(|name| contains(pairs, name)));
                keys_equal(pairs, &fields)
            };
            let circles = q("circles");
            let circles_ok = circles.is_none()
                || template(circles)
                || matches!(circles, Some(Data::List(rows)) if rows.len() <= 256 && rows.iter().all(circle_ok));
            if !circles_ok {
                errors.push(format!("{label} circles must be a bounded list or a template"));
            }
            spatial_include(&mut errors, &label, q("include"), &["geometry", "entities", "zones"]);
            spatial_limit(&mut errors, &label, q("max_results"), "max_results", 1, 4096);
        }
    }
    Ok(errors)
}
