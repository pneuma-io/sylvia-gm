//! A draft Builder is still making (no Ruleset, so no game basis) can be renamed, archived,
//! restored and trashed before play. Its lifecycle receipts have no basis turn or lock, and the
//! startup verifier must accept them: the profile here is the lifecycle paired run's final
//! database, whose drafts went through each of those commands.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use sylvia_store::AuthorityStore;

#[test]
fn a_profile_whose_drafts_changed_before_play_opens() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("draft-lifecycle-startup");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sylvia-app/tests/vectors/lifecycle");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(vectors.join("lifecycle_runs.sqlite3.gz")).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let database = root.join("authority.sqlite3");
    std::fs::write(&database, bytes).unwrap();
    let opened = AuthorityStore::open_for_application_owner(&database, None).map(drop);
    let _ = std::fs::remove_dir_all(&root);
    opened.unwrap();
}
