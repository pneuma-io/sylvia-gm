//! The migration SQL, digests and identities against `sql/schema_vectors.json`, recorded from the
//! frozen 0.4.1 schema.

mod common;

use sylvia_base::text;
use sylvia_base::Json;
use sylvia_store::schema::{self, identity_digest, Known};

fn vectors() -> Json {
    common::read_json("sql/schema_vectors.json")
}

#[test]
fn bundled_sqlite_is_the_chosen_library() {
    // The vectors were recorded with the reference environment's SQLite 3.49.1; the
    // build bundles 3.54.1 for CVE-2026-119375, and the vectors below still hold on it. A
    // dependency bump that changes the bundled library fails here, so it is a decision that
    // reruns these vectors, not a silent change to stored schema text.
    assert_eq!(sylvia_store::sqlite_version(), "3.54.1");
    assert_eq!(vectors()["sqlite_version"], "3.49.1");
}

#[test]
fn migration_names_and_digests_match_python() {
    let vectors = vectors();
    let expected = vectors["migrations"].as_array().unwrap();
    assert_eq!(expected.len(), 12);
    for row in expected {
        let version = row[0].as_i64().unwrap();
        let (got_version, name, sha256) = schema::migration_row(version);
        assert_eq!(got_version, version);
        assert_eq!(name, row[1], "migration {version} name");
        assert_eq!(sha256, row[2], "migration {version} digest");
    }
    assert_eq!(schema::PREDECESSOR_MIGRATION_5_SHA256, vectors["predecessor_migration_5_sha256"]);
    let extensions = &vectors["extensions"];
    let digests = schema::digests();
    assert_eq!(extensions["campaign_identity"][0], schema::CAMPAIGN_IDENTITY_EXTENSION_NAME);
    assert_eq!(extensions["campaign_identity"][1], digests.campaign_identity_delta.as_str());
    assert_eq!(extensions["lifecycle"][0], schema::LIFECYCLE_EXTENSION_NAME);
    assert_eq!(extensions["lifecycle"][1], digests.lifecycle_extension.as_str());
    assert_eq!(extensions["recovery"][0], schema::RECOVERY_EXTENSION_NAME);
    assert_eq!(extensions["recovery"][1], digests.recovery_extension.as_str());
    assert_eq!(extensions["purge"][0], schema::PURGE_EXTENSION_NAME);
    assert_eq!(extensions["purge"][1], digests.purge_extension.as_str());
}

#[test]
fn expected_extension_rows_match_python() {
    let vectors = vectors();
    for recovery in [false, true] {
        for purge in [false, true] {
            let key = format!(
                "recovery={},purge={}",
                if recovery { "True" } else { "False" },
                if purge { "True" } else { "False" }
            );
            let expected: Vec<Vec<String>> =
                serde_json::from_value(vectors["extension_rows"][&key].clone()).unwrap();
            let got: Vec<Vec<String>> = schema::expected_campaign_extension_rows(recovery, purge)
                .into_iter()
                .map(|row| row.to_vec())
                .collect();
            assert_eq!(got, expected, "{key}");
        }
    }
}

#[test]
fn every_expected_schema_identity_matches_python() {
    let vectors = vectors();
    let expected = vectors["schema_identities"].as_object().unwrap();
    assert_eq!(expected.len(), Known::ALL.len());
    for known in Known::ALL {
        let entry = &expected[known.vector_key()];
        let (tables, sha256) = identity_digest(known.identity());
        assert_eq!(tables as u64, entry["tables"].as_u64().unwrap(), "{known:?} table count");
        assert_eq!(sha256, entry["sha256"].as_str().unwrap(), "{known:?} identity");
    }
}

#[test]
fn trigger_identity_matches_python() {
    let expected: Vec<(String, String)> =
        serde_json::from_value(vectors()["trigger_identity"].clone()).unwrap();
    assert_eq!(schema::expected_trigger_identity(), &expected);
}

#[test]
fn python_whitespace_and_casefold_tables_match_python() {
    let vectors = vectors();
    // The store folds schema text with the shared `sylvia_base::text` tables; check them
    // against what the generator read from this snapshot's interpreter.
    let whitespace: Vec<u32> = serde_json::from_value(vectors["python_whitespace"].clone()).unwrap();
    let table = vectors["casefold_to_ascii"].as_object().unwrap();
    let mut listed = 0;
    for code in 0..=0x10FFFF_u32 {
        let Some(c) = char::from_u32(code) else { continue };
        assert_eq!(text::is_space(c), whitespace.contains(&code), "U+{code:04X} isspace");
        if code >= 0x80 {
            let folded = text::casefold(&c.to_string());
            let expected = table.get(&format!("{code:04X}")).and_then(Json::as_str);
            assert_eq!(folded.is_ascii().then_some(folded.as_str()), expected, "U+{code:04X} casefold");
            listed += usize::from(expected.is_some());
        }
    }
    assert_eq!(listed, table.len());
}

/// The repair extension and the schema state it makes are Rust's own (0.5), so they have no
/// recorded vector; these pins make any change to them a deliberate schema change.
#[test]
fn the_repair_extension_and_its_schema_state_are_pinned() {
    let row = schema::repair_extension_row();
    assert_eq!(row[0], schema::REPAIR_EXTENSION_NAME);
    assert_eq!(row[1], "6803509fe20e6260561de7202e5ea9f965acc49ca26c588c8ab41d9d6b7ce578");
    assert_eq!(
        (row[2].as_str(), row[3].as_str()),
        (schema::RECOVERY_EXTENSION_NAME, schema::digests().recovery_extension.as_str())
    );
    assert!(!Known::ALL.contains(&Known::RepairEffort));
    let (tables, sha256) = identity_digest(Known::RepairEffort.identity());
    let (effort_tables, effort_sha256) = identity_digest(Known::Effort.identity());
    assert_eq!(tables, effort_tables, "the extension rebuilds two tables and adds none");
    assert_ne!(sha256, effort_sha256);
    assert_eq!(sha256, "6c61fbfd9f48b3c5f7ef51d270b9cecbb867f1fb5afa51a926f398085e5f4321");
}
