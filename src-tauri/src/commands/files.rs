//! Files the player chooses: dialogs and checked archive handoff.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::{Manager, WebviewWindow};
use crate::exports::{ExportGuard, Exports};

// Every file dialog belongs to the window that asked for it. A Linux AppImage runs with its own
// read-only mount as the working folder, and must keep it because its web view finds helper
// programs relative to it; a dialog would otherwise open there, so name the home folder.
pub(crate) fn file_dialog(window: &WebviewWindow) -> rfd::AsyncFileDialog {
    let dialog = rfd::AsyncFileDialog::new().set_parent(window);
    #[cfg(target_os = "linux")]
    let dialog = match std::env::var_os("HOME") {
        Some(home) => dialog.set_directory(home),
        None => dialog,
    };
    dialog
}

/// Holds an export to `destination` in [`Exports`] while it runs, so a close can wait for it.
pub(crate) fn export_started(window: &WebviewWindow, destination: &Path) -> Option<ExportGuard> {
    let app = window.app_handle();
    let name = destination
        .file_name()
        .map_or_else(|| destination.display().to_string(), |name| name.to_string_lossy().into_owned());
    app.try_state::<Exports>().map(|exports| exports.begin(app, name))
}

/// Records whether the export's file was saved; the guard ends the export when dropped.
pub(crate) fn export_finished(export: Option<&mut ExportGuard>, result: &Result<Value, String>) {
    if let (Some(export), Ok(_)) = (export, result) {
        export.saved();
    }
}

/// The suggested file name for a campaign export: its title, made safe as a file name on
/// Windows and Linux, or "Sylvia campaign" when there is no usable title.
pub(crate) fn campaign_export_file_name(title: Option<&str>) -> String {
    format!("{}.sylvia-gm-campaign", file_stem_from_title(title.unwrap_or_default(), "Sylvia campaign"))
}

fn file_stem_from_title(title: &str, fallback: &str) -> String {
    const LONGEST: usize = 80;
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c })
        .collect();
    let words = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem: String = words.trim_start_matches(['.', ' ']).chars().take(LONGEST).collect();
    let stem = stem.trim_end_matches(['.', ' ']);
    // Windows refuses device names as file names, with or without an extension.
    let device = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (device.len() == 4
            && (device.starts_with("COM") || device.starts_with("LPT"))
            && device.as_bytes()[3].is_ascii_digit()
            && device.as_bytes()[3] != b'0');
    if stem.is_empty() || reserved {
        fallback.to_owned()
    } else {
        stem.to_owned()
    }
}

pub(crate) fn handoff_package_archive(payload: Value, destination: &Path) -> Result<Value, String> {
    deliver_owner_archive(payload, destination, "sylvia-gm-package", "package")
}

pub(crate) fn handoff_content_archive(
    payload: Value,
    destination: &Path,
    extension: &str,
) -> Result<Value, String> {
    deliver_owner_archive(payload, destination, extension, "content")
}

/// Size and SHA-256 of a file, read in chunks.
pub(crate) fn file_size_and_sha256(path: &Path) -> std::io::Result<(u64, String)> {
    let mut input = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut bytes = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
        bytes += count as u64;
    }
    Ok((bytes, hex::encode(digest.finalize())))
}

/// The owner writes each export to a working copy in its data folder. The shell checks that copy against the
/// owner's receipt, copies it to the file the person chose, checks the chosen file the same way, and then removes
/// the working copy, whether or not the save succeeded, so no second copy of the archive stays behind.
pub(crate) fn deliver_owner_archive(
    payload: Value,
    destination: &Path,
    extension: &str,
    noun: &str,
) -> Result<Value, String> {
    if destination.extension().and_then(|value| value.to_str()) != Some(extension) {
        return Err(format!(
            "Sylvia GM {noun} exports require the .{extension} extension"
        ));
    }
    let source_text = payload
        .get("artifact_path")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Authority {noun} export did not produce a handoff artifact"))?;
    let source = PathBuf::from(source_text)
        .canonicalize()
        .map_err(|_| format!("Authority {noun} export artifact is unavailable"))?;
    if !source.is_file() || source.extension().and_then(|value| value.to_str()) != Some(extension) {
        return Err(format!(
            "Authority export artifact is not a Sylvia GM {noun} archive"
        ));
    }
    // Choosing the working copy itself as the destination keeps it: it is then the person's file.
    if destination.canonicalize().ok().as_deref() == Some(source.as_path()) {
        return Err(format!(
            "Choose a place outside Sylvia GM's data folder for the {noun} archive"
        ));
    }
    let delivered = deliver_checked_archive(&payload, &source, destination, noun);
    let _ = std::fs::remove_file(&source);
    delivered
}

pub(crate) fn deliver_checked_archive(
    payload: &Value,
    source: &Path,
    destination: &Path,
    noun: &str,
) -> Result<Value, String> {
    let export = payload
        .get("export")
        .ok_or_else(|| format!("Authority {noun} export receipt is unavailable"))?;
    let expected_bytes = export
        .get("byte_count")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("Authority {noun} export size is unavailable"))?;
    let expected_sha256 = export
        .get("archive_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Authority {noun} export hash is unavailable"))?;
    let exact = |path: &Path| {
        file_size_and_sha256(path)
            .map(|(bytes, sha256)| bytes == expected_bytes && sha256 == expected_sha256)
            .unwrap_or(false)
    };
    if !exact(source) {
        return Err(format!(
            "Authority {noun} export artifact failed exact-byte verification"
        ));
    }
    std::fs::copy(source, destination)
        .map_err(|_| format!("Sylvia GM could not save the selected {noun} archive"))?;
    if !exact(destination) {
        return Err(format!(
            "The saved {noun} archive does not match the export; export it again"
        ));
    }
    Ok(json!({
        "status": "exported",
        "file_name": destination.file_name().and_then(|value| value.to_str()),
        "export": export,
    }))
}

pub(crate) fn handoff_export_archive(payload: Value, destination: &Path) -> Result<Value, String> {
    deliver_owner_archive(payload, destination, "sylvia-gm-campaign", "campaign")
}

#[cfg(test)]
mod export_file_name_tests {
    use super::campaign_export_file_name;

    #[test]
    fn the_suggested_name_is_the_campaign_title() {
        assert_eq!(campaign_export_file_name(Some("A Debt in Iron")), "A Debt in Iron.sylvia-gm-campaign");
        assert_eq!(campaign_export_file_name(Some("Ash & Ember: Part 2")), "Ash & Ember Part 2.sylvia-gm-campaign");
        assert_eq!(
            campaign_export_file_name(Some("  Who/what?  <the>  \"end\"\t\n.. ")),
            "Who what the end.sylvia-gm-campaign"
        );
        assert_eq!(campaign_export_file_name(Some("Élodie's Saga")), "Élodie's Saga.sylvia-gm-campaign");
    }

    #[test]
    fn unusable_titles_fall_back_to_a_plain_name() {
        for title in [None, Some(""), Some("   "), Some("..."), Some("???"), Some("CON"), Some("nul.txt"), Some("Com3")] {
            assert_eq!(campaign_export_file_name(title), "Sylvia campaign.sylvia-gm-campaign", "{title:?}");
        }
        assert_eq!(campaign_export_file_name(Some("Console")), "Console.sylvia-gm-campaign");
        assert_eq!(campaign_export_file_name(Some("COM0")), "COM0.sylvia-gm-campaign");
    }

    #[test]
    fn long_titles_are_shortened_without_a_trailing_dot_or_space() {
        let name = campaign_export_file_name(Some(&format!("{} end", "x".repeat(79))));
        assert_eq!(name, format!("{}.sylvia-gm-campaign", "x".repeat(79)));
        let title = "word ".repeat(30);
        let stem = campaign_export_file_name(Some(&title)).trim_end_matches(".sylvia-gm-campaign").to_owned();
        assert!(stem.chars().count() <= 80 && !stem.ends_with(' '), "{stem:?}");
    }
}

#[cfg(test)]
mod selected_file_handoff_tests {
    use super::{handoff_content_archive, handoff_export_archive};
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture_root(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock follows Unix epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("sylvia-gm-handoff-{name}-{nonce}"));
        fs::create_dir_all(root.join("exports")).expect("create handoff fixture directory");
        root
    }

    fn receipt(path: &Path, bytes: &[u8]) -> Value {
        json!({
            "artifact_path": path,
            "export": {
                "campaign_id": "campaign-portable",
                "archive_sha256": hex::encode(Sha256::digest(bytes)),
                "byte_count": bytes.len(),
            },
        })
    }

    #[test]
    fn selected_export_handoff_copies_exact_bytes_and_removes_the_working_copy() {
        let root = fixture_root("campaign");
        let working = root
            .join("exports")
            .join("export-file-1.sylvia-gm-campaign");
        let selected_destination = root.join("selected.sylvia-gm-campaign");
        let archive_bytes = b"sealed portable campaign fixture";
        fs::write(&working, archive_bytes).expect("write private owner artifact");

        let result =
            handoff_export_archive(receipt(&working, archive_bytes), &selected_destination)
                .expect("copy owner artifact to selected destination");

        assert_eq!(
            fs::read(&selected_destination).expect("read selected destination"),
            archive_bytes
        );
        assert!(!working.exists(), "no second copy stays in the data folder");
        assert_eq!(result["status"], "exported");
        assert_eq!(result["file_name"], "selected.sylvia-gm-campaign");
        assert_eq!(result["export"]["campaign_id"], "campaign-portable");
        assert!(result.get("artifact_path").is_none());
        fs::remove_dir_all(root).expect("remove handoff fixture directory");
    }

    #[test]
    fn plan_and_package_handoffs_also_remove_the_working_copy() {
        let root = fixture_root("content");
        for extension in ["sylvia-gm-plan", "sylvia-gm-package"] {
            let working = root.join("exports").join(format!("export-1.{extension}"));
            let selected = root.join(format!("selected.{extension}"));
            fs::write(&working, b"content archive").expect("write working copy");
            handoff_content_archive(receipt(&working, b"content archive"), &selected, extension)
                .expect("deliver content archive");
            assert_eq!(
                fs::read(&selected).expect("read selected"),
                b"content archive"
            );
            assert!(!working.exists(), "{extension}: working copy removed");
        }
        fs::remove_dir_all(root).expect("remove handoff fixture directory");
    }

    #[test]
    fn a_working_copy_that_fails_its_receipt_is_not_saved_and_is_still_removed() {
        let root = fixture_root("mismatch");
        let working = root
            .join("exports")
            .join("export-file-2.sylvia-gm-campaign");
        let selected_destination = root.join("selected.sylvia-gm-campaign");
        fs::write(&working, b"changed bytes").expect("write working copy");

        let error =
            handoff_export_archive(receipt(&working, b"original bytes"), &selected_destination)
                .expect_err("a working copy that differs from its receipt is refused");

        assert!(error.contains("exact-byte verification"), "{error}");
        assert!(
            !selected_destination.exists(),
            "nothing is written to the chosen place"
        );
        assert!(
            !working.exists(),
            "the refused working copy does not accumulate"
        );
        fs::remove_dir_all(root).expect("remove handoff fixture directory");
    }

    #[test]
    fn choosing_the_working_copy_itself_keeps_it() {
        let root = fixture_root("same");
        let working = root
            .join("exports")
            .join("export-file-3.sylvia-gm-campaign");
        fs::write(&working, b"archive").expect("write working copy");

        let error = handoff_export_archive(receipt(&working, b"archive"), &working)
            .expect_err("the working copy cannot be its own destination");

        assert!(error.contains("outside Sylvia GM's data folder"), "{error}");
        assert_eq!(fs::read(&working).expect("working copy kept"), b"archive");
        fs::remove_dir_all(root).expect("remove handoff fixture directory");
    }
}
