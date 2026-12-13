//! The frozen portable archive ABI against its recorded vectors (`tests/vectors/campaign_archive`):
//! the portable tables, every source schema claim, the
//! expected lineages, and `validate_migration_provenance` on valid and damaged provenance.

mod common;

use serde_json::json;
use sylvia_base::Json;
use sylvia_store::campaign_archive::{
    self, EXPECTED_SCHEMA_EXTENSION_PROVENANCE, PURGE_SCHEMA_EXTENSION_PROVENANCE,
    REPAIR_SCHEMA_EXTENSION_PROVENANCE, SCHEMA_EXTENSION_FIELDS, TABLES,
};
use sylvia_store::schema;
use sylvia_store::StoreError;

fn record() -> Json {
    common::read_json("tests/vectors/campaign_archive/archive_abi.json")
}

fn extension(row: &(&str, &str, &str, &str)) -> Json {
    let values = [row.0, row.1, row.2, row.3];
    Json::Object(
        SCHEMA_EXTENSION_FIELDS
            .iter()
            .zip(values)
            .map(|(key, value)| ((*key).to_owned(), json!(value)))
            .collect(),
    )
}

#[test]
fn tables_claims_and_lineages_are_pythons() {
    let record = record();
    let tables: Vec<Json> =
        TABLES.iter().map(|table| json!([table.name, table.columns, table.keys])).collect();
    assert_eq!(Json::Array(tables), record["tables"]);
    for version in campaign_archive::SOURCE_AUTHORITY_SCHEMA_VERSIONS {
        assert_eq!(
            json!(campaign_archive::source_authority_schema_claim_sha256(version)),
            record["schema_claims"][version.to_string()],
            "schema claim {version}"
        );
        let lineage: Vec<Json> = campaign_archive::expected_migrations(version)
            .iter()
            .map(|(number, name, sha256)| json!({"version": number, "applied_name": name, "sql_sha256": sha256}))
            .collect();
        assert_eq!(
            Json::Array(lineage),
            record["migration_lineages"][version.to_string()],
            "lineage {version}"
        );
    }
    let extensions: Vec<Json> = EXPECTED_SCHEMA_EXTENSION_PROVENANCE.iter().map(extension).collect();
    assert_eq!(Json::Array(extensions), record["extension_lineage"]);
    assert_eq!(extension(&PURGE_SCHEMA_EXTENSION_PROVENANCE), record["purge_extension"]);
}

#[test]
fn migration_provenance_is_validated_as_python_validates_it() {
    let mut failures = Vec::new();
    for case in record()["provenance_cases"].as_array().unwrap() {
        let enforce = case["enforce"].as_bool().unwrap();
        let label = format!("{} (enforce {enforce})", case["name"]);
        let got = match campaign_archive::validate_migration_provenance(
            &case["value"],
            enforce,
            &case["version"],
        ) {
            Ok(()) => json!({"ok": null}),
            Err(StoreError::Other(_)) => json!({"error": "TypeError", "code": null}),
            Err(error) => match error.rejection() {
                Some(coded) => json!({"error": coded.error_type.unwrap_or_default(), "code": coded.code}),
                None => json!({"error": format!("{error:?}")}),
            },
        };
        let want = common::intended("campaign_archive", case["name"].as_str().unwrap())
            .unwrap_or_else(|| case["outcome"].clone());
        if got != want {
            failures.push(format!("{label}: Rust {got}, expected {want}"));
        }
    }
    assert!(failures.is_empty(), "{} cases differ:\n{}", failures.len(), failures.join("\n"));
}

/// The repair extension's row (not in the 0.4.1 record) is the schema's own row for it.
#[test]
fn the_repair_extension_row_is_the_schemas() {
    let row = schema::repair_extension_row();
    let pinned = REPAIR_SCHEMA_EXTENSION_PROVENANCE;
    assert_eq!(row.to_vec(), vec![pinned.0, pinned.1, pinned.2, pinned.3]);
}

/// An archive from a repaired profile lists the repair row among its extensions, in sorted order,
/// with or without the purge row; only the current schema can hold it.
#[test]
fn provenance_with_the_repair_extension_is_valid_only_for_the_current_schema() {
    let cases = record()["provenance_cases"].as_array().unwrap().clone();
    let case =
        |name: &str| cases.iter().find(|case| case["name"] == name && case["enforce"] == true).unwrap();
    let with_repair = |name: &str| {
        let mut value = case(name)["value"].clone();
        let rows = value["schema_extensions"].as_array_mut().unwrap();
        rows.push(extension(&REPAIR_SCHEMA_EXTENSION_PROVENANCE));
        rows.sort_by_key(|row| row["extension_name"].as_str().unwrap().to_owned());
        value
    };
    for name in ["valid", "with_purge"] {
        let value = with_repair(name);
        assert!(campaign_archive::provenance_has_repair_extension(
            &json!({"migration_provenance": value}).as_object().unwrap().clone()
        ));
        campaign_archive::validate_migration_provenance(&value, true, &json!(12))
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
    }
    let refused = |value: &Json, version: i64| {
        let error =
            campaign_archive::validate_migration_provenance(value, true, &json!(version)).unwrap_err();
        error.rejection().map(|coded| coded.code)
    };
    let older = with_repair("valid_11");
    assert_eq!(refused(&older, 11).as_deref(), Some("portable_export_invalid_migration_provenance"));
    let mut unsorted = with_repair("valid");
    unsorted["schema_extensions"].as_array_mut().unwrap().rotate_left(1);
    assert_eq!(refused(&unsorted, 12).as_deref(), Some("portable_export_invalid_migration_provenance"));
}
