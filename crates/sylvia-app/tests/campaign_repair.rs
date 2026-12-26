//! The repair copy of a saved campaign (`docs/design/campaign-repair.md`): unpacked for Builder,
//! packed back, and checked. The archive is the archive validation vectors' `story_exported`, a
//! campaign in play with state, history and the GM's private records.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::campaign_repair::{
    check_repair_folder, drop_private_records, pack_repair_folder, repair_changes, unpack_campaign_archive,
    CampaignRepairCheck, CheckStage, DropRefused, RepairCheck, RepairProblem,
};
use sylvia_base::hash::sha256_hex;
use sylvia_domain::package_archive::zipfile::ZipArchive;
use sylvia_domain::package_archive::zipfile_write::{ZipMember, ZipWriter};
use sylvia_store::archive_row::{remade_manifest_bytes, ArchiveMember, ArchiveRow};
use sylvia_store::campaign_archive::CapturedRows;

fn story_archive() -> Vec<u8> {
    let vectors =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sylvia-store/tests/vectors/archive_validation");
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("validation_runs.json")).unwrap())
            .unwrap();
    let mut data = Vec::new();
    GzDecoder::new(std::fs::File::open(vectors.join("archives.bin.gz")).unwrap())
        .read_to_end(&mut data)
        .unwrap();
    let case =
        record["cases"].as_array().unwrap().iter().find(|case| case["name"] == "story_exported").unwrap();
    let (offset, length) =
        (case["offset"].as_u64().unwrap() as usize, case["length"].as_u64().unwrap() as usize);
    data[offset..offset + length].to_vec()
}

/// A fresh folder holding the original export, its repair folder and the private records file.
struct Copy {
    root: PathBuf,
    original: PathBuf,
    folder: PathBuf,
    private: PathBuf,
}

/// `archive` with each authority line passed through `edit` and its manifest remade to match, so
/// the edited lines are its only damage. `scratch` holds the archive while it is read.
fn archive_with(archive: &[u8], scratch: &Path, edit: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    std::fs::create_dir_all(scratch).unwrap();
    let source = scratch.join("source.sylvia-gm-campaign");
    std::fs::write(&source, archive).unwrap();
    let file = std::fs::File::open(&source).unwrap();
    let zip = ZipArchive::open_file(&file).unwrap();
    let read = |name: &str| {
        let info = zip.infos().iter().find(|info| info.filename == name).unwrap();
        let mut data = Vec::new();
        zip.read_chunks(info, 65_536, |chunk| -> Result<(), ()> {
            data.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap();
        data
    };
    let mut authority = Vec::new();
    for line in read("authority.jsonl").split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
        authority.extend(edit(line));
        authority.push(b'\n');
    }
    let rows =
        CapturedRows::from_rows(authority.split(|byte| *byte == b'\n').filter_map(ArchiveRow::parse_line));
    let mut writer = ZipWriter::new();
    let mut members = Vec::new();
    let member = |name: &str| ZipMember {
        filename: name.to_owned(),
        date_time: (1980, 1, 1, 0, 0, 0),
        compress_type: 0,
        create_system: 3,
        external_attr: 0o100600 << 16,
    };
    for info in zip.infos().iter().filter(|info| info.filename != "manifest.json") {
        let data = if info.filename == "authority.jsonl" { authority.clone() } else { read(&info.filename) };
        writer.writestr(member(&info.filename), &data).unwrap();
        members.push(ArchiveMember {
            name: info.filename.clone(),
            byte_count: data.len() as i64,
            sha256: sha256_hex(&data),
        });
    }
    let base: serde_json::Value = serde_json::from_slice(&read("manifest.json")).unwrap();
    writer.writestr(member("manifest.json"), &remade_manifest_bytes(&base, &rows, &members)).unwrap();
    writer.finish()
}

impl Copy {
    fn new(name: &str) -> Self {
        Self::of(name, &story_archive())
    }

    /// A copy of `archive` rather than the story.
    fn of(name: &str, archive: &[u8]) -> Self {
        let root =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("campaign-repair").join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let original = root.join("original.sylvia-gm-campaign");
        std::fs::write(&original, archive).unwrap();
        let copy = Self {
            folder: root.join("folder"),
            private: root.join("provider-private.jsonl"),
            original,
            root,
        };
        unpack_campaign_archive(&copy.original, &copy.folder, &copy.private).unwrap();
        copy
    }

    fn table(&self, table: &str) -> PathBuf {
        self.folder.join("authority").join(format!("{table}.jsonl"))
    }

    /// Replace the first occurrence of `from` in a table file.
    fn edit(&self, table: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.table(table)).unwrap();
        assert!(text.contains(from), "{table} has no {from:?}:\n{text}");
        std::fs::write(self.table(table), text.replacen(from, to, 1)).unwrap();
    }

    async fn check(&self) -> RepairCheck {
        check_repair_folder(&self.folder, &self.original, &self.private, &self.root.join("scratch"))
            .await
            .unwrap()
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn an_unchanged_folder_packs_into_the_original_bytes() {
    let copy = Copy::new("round-trip");
    let packed = copy.root.join("packed.sylvia-gm-campaign");
    let result = pack_repair_folder(&copy.folder, &copy.original, &copy.private, &packed).unwrap();
    assert!(result.unused_files.is_empty() && result.missing_blobs.is_empty(), "{result:?}");
    assert!(std::fs::read(&packed).unwrap() == std::fs::read(&copy.original).unwrap(), "the archive changed");
}

#[test]
fn the_folder_reads_like_files_a_person_would_edit() {
    let copy = Copy::new("layout");
    assert!(copy.folder.join("manifest.json").is_file());
    assert!(copy.private.is_file(), "the GM's private records are kept outside the folder");
    assert!(!copy.folder.join("provider-private.jsonl").exists());
    let messages = std::fs::read_to_string(copy.table("agent_session_messages")).unwrap();
    assert_eq!(messages.lines().count(), 13);
    assert!(
        messages.contains("\"content_json\":{"),
        "a lossless JSON column is nested, not escaped text:\n{messages}"
    );
    let packages = std::fs::read_dir(copy.folder.join("packages")).unwrap().count();
    assert!(packages > 0, "each package's files are unpacked to read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unchanged_copy_passes_the_check() {
    let check = Copy::new("passes").check().await;
    assert!(check.passes(), "{check:#?}");
}

/// The check's disposable store goes when the check ends: after a pass, after problems the
/// check reports, and after a failure that stops it early (here, a missing original export).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_removes_its_scratch_however_it_ends() {
    let copy = Copy::new("scratch");
    let scratch = copy.root.join("scratch");
    assert!(copy.check().await.passes());
    assert!(!scratch.exists(), "after a pass");

    std::fs::write(copy.folder.join("notes.md"), "scratch").unwrap();
    assert!(!copy.check().await.problems.is_empty());
    assert!(!scratch.exists(), "after a check that found problems");

    let missing = copy.root.join("no-such-export.sylvia-gm-campaign");
    let failed = check_repair_folder(&copy.folder, &missing, &copy.private, &scratch).await;
    assert!(failed.is_err(), "{failed:?}");
    assert!(!scratch.exists(), "after a check that failed early");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_outside_the_portable_form_is_reported() {
    let copy = Copy::new("unused");
    std::fs::write(copy.folder.join("notes.md"), "scratch").unwrap();
    let check = copy.check().await;
    assert_eq!(check.problems.len(), 1, "{check:#?}");
    assert_eq!(check.problems[0].stage, CheckStage::Pack);
    assert_eq!(check.problems[0].code, "repair_file_unused");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_truncated_history_entry_fails_the_check() {
    let copy = Copy::new("history");
    let messages = std::fs::read_to_string(copy.table("agent_session_messages")).unwrap();
    let last = messages.lines().last().unwrap();
    let cut = &last[..last.len() / 2];
    std::fs::write(copy.table("agent_session_messages"), messages.replacen(last, cut, 1)).unwrap();
    let check = copy.check().await;
    let problem = only_problem(&check);
    assert_eq!(problem.code, "portable_export_invalid_authority_framing");
    assert_eq!(place(problem), ("authority/agent_session_messages.jsonl", 13, None), "{problem:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_package_lock_fails_the_check() {
    let copy = Copy::new("lock");
    let memberships = std::fs::read_to_string(copy.table("campaign_lock_memberships")).unwrap();
    let sha = memberships.split("\"content_sha256\":\"").nth(1).unwrap()[..64].to_owned();
    copy.edit("campaign_lock_memberships", &sha, &"0".repeat(64));
    let check = copy.check().await;
    let problem = only_problem(&check);
    assert_eq!(problem.code, "portable_export_invalid_package_graph");
    assert_eq!(
        place(problem),
        ("authority/campaign_lock_memberships.jsonl", 1, Some("content_sha256")),
        "{problem:#?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_state_value_fails_the_check() {
    let copy = Copy::new("state");
    let state = std::fs::read_to_string(copy.table("campaign_state")).unwrap();
    let value_at = state.find("\"value_json\":").unwrap() + "\"value_json\":".len();
    let rest = &state[value_at..];
    let broken = format!(
        "{}\"value_json\":\"{{not json\"{}",
        &state[..value_at - "\"value_json\":".len()],
        skip_value(rest)
    );
    std::fs::write(copy.table("campaign_state"), broken).unwrap();
    let check = copy.check().await;
    let problem = only_problem(&check);
    assert!(problem.message.starts_with("Expecting property name"), "{problem:#?}");
    assert_eq!(place(problem), ("authority/campaign_state.jsonl", 1, Some("value_json")), "{problem:#?}");
    let record = problem.record.as_ref().unwrap();
    assert_eq!(record.table.as_deref(), Some("campaign_state"));
    assert!(record.campaign_id.is_some(), "the refusal names the campaign: {record:#?}");
}

#[test]
fn an_unchanged_copy_changes_no_rows() {
    let copy = Copy::new("no-changes");
    assert_eq!(repair_changes(&copy.original, &copy.folder, &copy.private).unwrap(), Default::default());
}

#[test]
fn the_changes_name_each_edited_and_removed_row() {
    let copy = Copy::new("changes");
    let memberships = std::fs::read_to_string(copy.table("campaign_lock_memberships")).unwrap();
    let sha = memberships.split("\"content_sha256\":\"").nth(1).unwrap()[..64].to_owned();
    copy.edit("campaign_lock_memberships", &sha, &"0".repeat(64));
    let messages = std::fs::read_to_string(copy.table("agent_session_messages")).unwrap();
    let last = messages.lines().last().unwrap();
    std::fs::write(copy.table("agent_session_messages"), messages.replacen(&format!("{last}\n"), "", 1))
        .unwrap();
    let changes =
        serde_json::to_value(repair_changes(&copy.original, &copy.folder, &copy.private).unwrap().rows)
            .unwrap();
    let changes = changes.as_array().unwrap();
    assert_eq!(changes.len(), 2, "{changes:#?}");
    assert_eq!(changes[0]["table"], "campaign_lock_memberships");
    assert_eq!(changes[0]["change"], "changed");
    assert_eq!(changes[0]["columns"], serde_json::json!(["content_sha256"]));
    assert_eq!(changes[1]["table"], "agent_session_messages");
    assert_eq!(changes[1]["change"], "removed");
    assert!(changes.iter().all(|change| !change["key"].as_array().unwrap().is_empty()), "{changes:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn builder_reads_each_problem_at_its_place() {
    let copy = Copy::new("reported");
    let memberships = std::fs::read_to_string(copy.table("campaign_lock_memberships")).unwrap();
    let sha = memberships.split("\"content_sha256\":\"").nth(1).unwrap()[..64].to_owned();
    copy.edit("campaign_lock_memberships", &sha, &"0".repeat(64));
    let reported = serde_json::to_value(CampaignRepairCheck::from(&copy.check().await)).unwrap();
    assert_eq!(reported["status"], "fails");
    assert_eq!(reported["checks_run"], serde_json::json!(["pack", "admission"]));
    let problem = &reported["problems"][0];
    assert_eq!(problem["stage"], "admission");
    assert_eq!(problem["file"], "authority/campaign_lock_memberships.jsonl");
    assert_eq!(problem["line"], 1);
    assert_eq!(problem["column"], "content_sha256");
    let passing = serde_json::to_value(CampaignRepairCheck::from(&RepairCheck::default())).unwrap();
    assert_eq!(passing["status"], "passes");
    assert_eq!(passing["checks_run"], serde_json::json!(["pack", "admission", "open"]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn damaged_private_records_are_each_named_and_can_only_be_dropped() {
    let copy = Copy::new("private");
    let records = std::fs::read_to_string(&copy.private).unwrap();
    let lines: Vec<&str> = records.lines().collect();
    assert_eq!(lines.len(), 2, "the GM's saved thinking and its continuation");
    let damaged = format!("{}\n{}\n", lines[0].replacen("\"dm-1\"", "\"dm-gone\"", 1), &lines[1][..40]);
    std::fs::write(&copy.private, damaged).unwrap();
    let reported = serde_json::to_value(CampaignRepairCheck::from(&copy.check().await)).unwrap();
    assert_eq!(reported["status"], "fails");
    // Builder's model reads this reply, so the saved thinking itself is never in it.
    for line in &lines {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let payload = row["payload"].to_string();
        assert!(payload.len() > 4 && !reported.to_string().contains(payload.trim_matches('"')), "{payload}");
    }
    let problems = reported["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 2, "{reported:#}");
    for (problem, line) in problems.iter().zip([1, 2]) {
        assert_eq!(problem["code"], "portable_export_invalid_private_records");
        assert_eq!(problem["table"], "provider_private_records");
        assert_eq!(problem["remedy"], serde_json::json!({"tool": "drop_private_records", "line": line}));
        assert_eq!(problem["file"], serde_json::Value::Null, "the private records aren't in the folder");
    }
    assert_eq!(problems[0]["column"], serde_json::Value::Null);
    assert_eq!(problems[0]["key"], serde_json::json!(["dm-gone", "att-9", 0]));

    assert!(matches!(
        drop_private_records(&copy.private, &[2, 3]),
        Err(DropRefused::NoSuchLines(lines)) if lines == [3]
    ));
    assert_eq!(std::fs::read_to_string(&copy.private).unwrap().lines().count(), 2, "nothing was dropped");
    let dropped = drop_private_records(&copy.private, &[1, 2]).unwrap();
    assert_eq!(dropped.iter().map(|row| row.line).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(dropped[0].key, [serde_json::json!("dm-gone"), "att-9".into(), 0.into()]);
    let check = copy.check().await;
    assert!(check.passes(), "{check:#?}");
    let changes =
        serde_json::to_value(repair_changes(&copy.original, &copy.folder, &copy.private).unwrap().rows)
            .unwrap();
    assert_eq!(
        changes,
        serde_json::json!([
            {"table": "provider_private_records", "key": ["dm-1", "att-9", 0], "change": "removed"},
            {"table": "provider_private_records", "key": ["dm-1", "att-9", 1], "change": "removed"},
        ])
    );
}

/// The first `campaign_state` line, made non-canonical by spacing that changes nothing it holds.
fn spaced(line: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(line).unwrap();
    text.replacen("{\"table\":\"campaign_state\",\"row\":", "{\"table\": \"campaign_state\", \"row\": ", 1)
        .into_bytes()
}

fn changes(copy: &Copy) -> serde_json::Value {
    serde_json::to_value(repair_changes(&copy.original, &copy.folder, &copy.private).unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_that_only_changes_spacing_or_key_order_passes() {
    let copy = Copy::new("spacing");
    let state = std::fs::read_to_string(copy.table("campaign_state")).unwrap();
    let first = state.lines().next().unwrap();
    let mut record: serde_json::Map<String, serde_json::Value> = serde_json::from_str(first).unwrap();
    let row = record.remove("row").unwrap();
    let reversed: serde_json::Map<String, serde_json::Value> =
        row.as_object().unwrap().clone().into_iter().rev().collect();
    let edited =
        format!("{{\"row\": {}, \"table\": \"campaign_state\"}}", serde_json::to_string(&reversed).unwrap());
    std::fs::write(copy.table("campaign_state"), state.replacen(first, &edited, 1)).unwrap();
    let check = copy.check().await;
    assert!(check.passes(), "{check:#?}");
    assert_eq!(changes(&copy), serde_json::json!({"rows": [], "rewritten": 0}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_non_canonical_line_in_the_original_is_rewritten_without_an_edit() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("campaign-repair-canonical");
    let story = story_archive();
    assert!(archive_with(&story, &scratch, <[u8]>::to_vec) == story, "the helper changes only what it edits");
    let damaged = archive_with(&story, &scratch, |line| {
        if line.starts_with(b"{\"table\":\"campaign_state\"") {
            spaced(line)
        } else {
            line.to_vec()
        }
    });
    let _ = std::fs::remove_dir_all(&scratch);
    let copy = Copy::of("canonical", &damaged);
    let state = std::fs::read_to_string(copy.table("campaign_state")).unwrap();
    assert!(state.starts_with("{\"table\": \"campaign_state\""), "the unpack shows the line as saved");
    let check = copy.check().await;
    assert!(check.passes(), "{check:#?}");
    assert_eq!(changes(&copy), serde_json::json!({"rows": [], "rewritten": 1}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_json_column_saved_as_an_object_is_shown_as_changed() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("campaign-repair-object");
    let damaged = archive_with(&story_archive(), &scratch, |line| match ArchiveRow::parse_line(line) {
        Some(row) if row.table().name == "campaign_state" => row
            .map_columns(|column, value| match value {
                serde_json::Value::String(text) if column == "value_json" => {
                    serde_json::from_str(&text).unwrap()
                }
                other => other,
            })
            .line(),
        _ => line.to_vec(),
    });
    let _ = std::fs::remove_dir_all(&scratch);
    let copy = Copy::of("object", &damaged);
    let check = copy.check().await;
    assert!(check.passes(), "{check:#?}");
    let changes = changes(&copy);
    let rows = changes["rows"].as_array().unwrap();
    assert!(!rows.is_empty(), "{changes:#}");
    for row in rows {
        assert_eq!((&row["table"], &row["change"]), (&"campaign_state".into(), &"changed".into()), "{row}");
        assert_eq!(row["columns"], serde_json::json!(["value_json"]), "{row}");
    }
}

/// Every file under the copy's `packages/`.
fn package_files(copy: &Copy) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![copy.folder.join("packages")];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    assert!(!files.is_empty(), "the story unpacks its package's files");
    files
}

/// What each `repair_package_file_changed` problem says happened, with every problem from the pack.
async fn package_edits(copy: &Copy) -> Vec<String> {
    let check = copy.check().await;
    assert!(check.problems.iter().all(|problem| problem.stage == CheckStage::Pack), "{check:#?}");
    check
        .problems
        .iter()
        .filter(|problem| problem.code == "repair_package_file_changed")
        .map(|problem| problem.message.split(", but").next().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn package_file_edits_are_reported_not_ignored() {
    let copy = Copy::new("packages");
    let file = &package_files(&copy)[0];
    let mut changed = std::fs::read(file).unwrap();
    changed.extend_from_slice(b" ");
    std::fs::write(file, changed).unwrap();
    std::fs::write(file.with_file_name("added.txt"), "new").unwrap();
    let edits = package_edits(&copy).await;
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert!(edits.iter().any(|edit| edit.ends_with("added.txt was added")), "{edits:?}");
    assert!(edits.iter().any(|edit| edit.ends_with("was changed")), "{edits:?}");

    let copy = Copy::new("packages-removed");
    for file in package_files(&copy) {
        std::fs::remove_file(file).unwrap();
    }
    let edits = package_edits(&copy).await;
    assert!(!edits.is_empty() && edits.iter().all(|edit| edit.ends_with("was removed")), "{edits:?}");
}

fn only_problem(check: &RepairCheck) -> &RepairProblem {
    assert_eq!(check.problems.len(), 1, "{check:#?}");
    &check.problems[0]
}

/// The folder file, line and column a problem points at.
fn place(problem: &RepairProblem) -> (&str, u64, Option<&str>) {
    let location = problem.location.as_ref().expect("the problem is placed in the folder");
    (location.file.as_str(), location.line, location.column.as_deref())
}

/// The text after the JSON value `text` starts with.
fn skip_value(text: &str) -> &str {
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<serde_json::Value>();
    stream.next().unwrap().unwrap();
    &text[stream.byte_offset()..]
}
