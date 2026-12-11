//! The release signing key for in-app updates.
//!
//!     cargo xtask update-key generate --out <new file outside the checkout> [--passphrase-file <file>]
//!     cargo xtask update-key show --key <file> [--passphrase-file <file>]
//!
//! `generate` writes a passphrase-protected key file (an encrypted PKCS#8 PEM) that never existed
//! before, opens it again with the same passphrase (deleting it if that fails), and prints only
//! the public key, its derived id and the trust-list row to commit. The passphrase comes from a
//! file the key's owner fills in through the T3 secret prompt (`--passphrase-file`), so an agent
//! can run the command without seeing it, or is typed twice at the terminal (no echo). `show`
//! opens a key file, such as a backup, and prints the same. Nothing secret is printed, logged or
//! written anywhere but the chosen file. The steps around it are in
//! docs/operations/update-signing-key.md.

use crate::fail;
use crate::layout;
use crate::util::{self, error, Result};
use std::path::{Path, PathBuf};
use sylvia_update_signing::{self as signing, ReleaseKey, TrustedKey};
use zeroize::Zeroizing;

/// The keys this checkout's owner trusts.
pub(crate) const TRUST_LIST: &str = "crates/sylvia-owner/trusted-update-keys.json";
/// The first release that trusts a key: the oldest build an in-app update can start from.
pub(crate) const FIRST_TRUSTED_RELEASE: &str = "0.4.2";

/// The checkout's trust list.
pub(crate) fn trust_list(root: &Path) -> Result<Vec<TrustedKey>> {
    signing::parse_trust_list(&util::read(&root.join(TRUST_LIST))?).map_err(|e| error(e.0))
}

/// A passphrase from a file (its first line, as the T3 secret prompt writes it) or typed at the
/// terminal without echo. Never from an argument or the environment, which logs and process lists
/// can show.
pub(crate) fn passphrase(file: Option<&Path>, prompt: &str) -> Result<Zeroizing<String>> {
    let text = match file {
        Some(path) => {
            let raw = Zeroizing::new(util::read(path)?);
            let text =
                std::str::from_utf8(&raw).map_err(|_| error("The passphrase file is not UTF-8 text"))?;
            let line = text.strip_suffix('\n').unwrap_or(text);
            Zeroizing::new(line.strip_suffix('\r').unwrap_or(line).to_owned())
        }
        None => Zeroizing::new(
            rpassword::prompt_password(prompt)
                .map_err(|e| error(format!("The passphrase could not be read at the terminal: {e}")))?,
        ),
    };
    if text.is_empty() {
        fail!("The passphrase is empty");
    }
    Ok(text)
}

/// The file's absolute path with its folder resolved (links and `..` included).
fn resolved(path: &Path) -> Result<PathBuf> {
    let path = util::absolute(path);
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        fail!("{} is not a file path", path.display());
    };
    let parent = std::fs::canonicalize(parent)
        .map_err(|_| error(format!("The folder {} does not exist", parent.display())))?;
    Ok(parent.join(name))
}

/// Refuses a key file inside the checkout or a release folder, where a commit, the source ZIP or
/// an upload could carry it.
pub(crate) fn require_outside(path: &Path, folders: &[&Path]) -> Result<()> {
    let path = resolved(path)?;
    for folder in folders {
        if let Ok(folder) = std::fs::canonicalize(folder) {
            if path.starts_with(&folder) {
                fail!(
                    "The key file must be outside {}: keep it in a private folder of your own",
                    folder.display()
                );
            }
        }
    }
    Ok(())
}

/// Opens a key file with its passphrase. `folders` are the places it must not be in.
pub(crate) fn open_key(path: &Path, passphrase_file: Option<&Path>, folders: &[&Path]) -> Result<ReleaseKey> {
    require_outside(path, folders)?;
    let text = Zeroizing::new(util::read_text(path)?);
    let passphrase = passphrase(passphrase_file, "Passphrase for the update signing key: ")?;
    ReleaseKey::from_encrypted_pem(&text, &passphrase).map_err(|e| error(e.0))
}

fn describe(root: &Path, key: &ReleaseKey) -> Result<()> {
    let version = layout::release_version(root)?.version;
    println!("Public key: {}", hex::encode(key.public_key()));
    println!("Key id:     {}", key.key_id());
    println!();
    println!("Trust-list row (public; this is the only thing to send):");
    println!("{}", key.trusted(&version).row());
    Ok(())
}

fn require_long_enough(passphrase: &str) -> Result<()> {
    if passphrase.chars().count() < signing::MIN_PASSPHRASE {
        fail!(
            "The passphrase must have at least {} characters; nothing was written",
            signing::MIN_PASSPHRASE
        );
    }
    Ok(())
}

/// Makes a key, writes it to the new file `out` under `passphrase`, and opens the file again
/// with the same passphrase. A file that does not open to the same key is deleted, so no
/// unusable key file is ever left behind.
fn write_key(out: &Path, passphrase: &str) -> Result<ReleaseKey> {
    write_and_reopen(out, passphrase, passphrase)
}

/// [`write_key`], reopening with `reopen` (the same passphrase, except in the test that makes the
/// reopening fail).
fn write_and_reopen(out: &Path, passphrase: &str, reopen: &str) -> Result<ReleaseKey> {
    let key = ReleaseKey::generate().map_err(|e| error(e.0))?;
    let pem = key.to_encrypted_pem(passphrase).map_err(|e| error(e.0))?;
    util::write_new(out, pem.as_bytes())?;
    let reopened = util::read_text(out)
        .map(Zeroizing::new)
        .and_then(|text| ReleaseKey::from_encrypted_pem(&text, reopen).map_err(|e| error(e.0)));
    let problem = match reopened {
        Ok(back) if back.public_key() == key.public_key() => return Ok(key),
        Ok(_) => "it holds another key".to_owned(),
        Err(e) => e.0,
    };
    let removed = std::fs::remove_file(out).is_ok();
    fail!(
        "{} was written but does not open again with this passphrase ({problem}); {}",
        out.display(),
        if removed { "it was deleted" } else { "delete it by hand" }
    );
}

/// Writes a new key file at `out`, protected by a passphrase from `passphrase_file` or typed
/// twice at the terminal.
///
/// With `passphrase_file` (the T3 secret prompt's file, which the key's owner fills in), the
/// passphrase is read once from it, with one trailing newline removed, and never printed; there
/// is no second entry to compare, so the written file is opened again with it instead. Without
/// it, the passphrase is typed twice at the terminal.
pub(crate) fn generate(root: &Path, out: &Path, passphrase_file: Option<&Path>) -> Result<()> {
    require_outside(out, &[root])?;
    if let Some(file) = passphrase_file {
        require_outside(file, &[root])?;
    }
    let out = resolved(out)?;
    if std::fs::symlink_metadata(&out).is_ok() {
        fail!("{} already exists; this command never replaces a key file", out.display());
    }
    let chosen = match passphrase_file {
        Some(file) => passphrase(Some(file), "")?,
        None => {
            println!(
                "Choose a passphrase of at least {} characters. It is not shown as you type.",
                signing::MIN_PASSPHRASE
            );
            let first = passphrase(None, "New passphrase: ")?;
            require_long_enough(&first)?;
            let second = passphrase(None, "The same passphrase again: ")?;
            if *first != *second {
                fail!("The two passphrases differ; nothing was written");
            }
            first
        }
    };
    require_long_enough(&chosen)?;
    let key = write_key(&out, &chosen)?;
    println!();
    println!("Wrote the passphrase-protected key file {}", out.display());
    describe(root, &key)?;
    println!();
    println!("Next: back the file up (docs/operations/update-signing-key.md) and check each copy with");
    println!("  cargo xtask update-key show --key <copy>");
    Ok(())
}

/// Opens a key file and prints its public key, id and trust-list row.
pub(crate) fn show(root: &Path, key: &Path, passphrase_file: Option<&Path>) -> Result<()> {
    let key = open_key(key, passphrase_file, &[root])?;
    println!("The key file opens.");
    describe(root, &key)?;
    let trusted = trust_list(root)?;
    match trusted.iter().find(|row| row.key_id == key.key_id()) {
        Some(row) => println!("\nThis checkout trusts this key (added in {}).", row.added_in),
        None => println!("\nThis checkout does not trust this key yet ({TRUST_LIST})."),
    }
    Ok(())
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let usage =
        "usage: cargo xtask update-key generate --out FILE | show --key FILE, each [--passphrase-file FILE]";
    let mut action = None;
    let (mut out, mut key, mut passphrase_file) = (None, None, None);
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--out" => out = iter.next().map(PathBuf::from),
            "--key" => key = iter.next().map(PathBuf::from),
            "--passphrase-file" => passphrase_file = iter.next().map(PathBuf::from),
            "generate" | "show" if action.is_none() => action = Some(argument.clone()),
            _ => {
                eprintln!("{usage}");
                return 2;
            }
        }
    }
    let result = match (action.as_deref(), out, key) {
        (Some("generate"), Some(out), None) => generate(root, &out, passphrase_file.as_deref()),
        (Some("show"), None, Some(key)) => show(root, &key, passphrase_file.as_deref()),
        _ => {
            eprintln!("{usage}");
            return 2;
        }
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("update-key: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_files_inside_the_checkout_are_refused() {
        let root = util::root();
        for inside in [root.join("release-key.pem"), root.join("xtask").join("src").join("release-key.pem")] {
            assert!(require_outside(&inside, &[&root]).unwrap_err().0.contains("must be outside"));
        }
        let folder = util::TempDir::new("xtask-key-").unwrap();
        require_outside(&folder.path().join("key.pem"), &[&root]).unwrap();
        assert!(require_outside(&folder.path().join("missing").join("key.pem"), &[&root])
            .unwrap_err()
            .0
            .contains("does not exist"));
    }

    #[test]
    fn passphrase_files_give_their_first_line() {
        let folder = util::TempDir::new("xtask-pass-").unwrap();
        let file = folder.path().join("p");
        for (raw, expected) in
            [("one two three\n", "one two three"), ("crlf line\r\n", "crlf line"), ("bare", "bare")]
        {
            std::fs::write(&file, raw).unwrap();
            assert_eq!(*passphrase(Some(&file), "").unwrap(), expected);
        }
        std::fs::write(&file, "\n").unwrap();
        assert!(passphrase(Some(&file), "").is_err());
    }

    #[test]
    fn a_key_file_opens_from_a_passphrase_file() {
        let folder = util::TempDir::new("xtask-open-").unwrap();
        let key = ReleaseKey::from_seed([9; 32]);
        let file = folder.path().join("key.pem");
        std::fs::write(&file, key.to_encrypted_pem("test passphrase only").unwrap().as_bytes()).unwrap();
        let pass = folder.path().join("pass");
        std::fs::write(&pass, "test passphrase only\n").unwrap();
        let root = util::root();
        assert_eq!(open_key(&file, Some(&pass), &[&root]).unwrap().public_key(), key.public_key());
        std::fs::write(&pass, "another passphrase\n").unwrap();
        assert!(open_key(&file, Some(&pass), &[&root]).unwrap_err().0.contains("passphrase is wrong"));
    }

    #[test]
    fn the_checkout_trust_list_parses() {
        trust_list(&util::root()).unwrap();
    }

    /// `generate --passphrase-file`, as an agent runs it with the T3 secret prompt's file: test
    /// passphrases and temporary files only.
    #[test]
    fn generate_takes_its_passphrase_from_a_file() {
        let root = util::root();
        let folder = util::TempDir::new("xtask-generate-").unwrap();
        let pass = folder.path().join("secret");
        let out = folder.path().join("key.pem");

        // Too short: refused, and nothing is written.
        std::fs::write(&pass, "eleven char\n").unwrap();
        let refused = generate(&root, &out, Some(&pass)).unwrap_err();
        assert!(refused.0.contains("at least 12"), "{refused}");
        assert!(!out.exists());

        // A round trip: the file opens with the passphrase (its trailing newline removed).
        std::fs::write(&pass, "a test passphrase only\r\n").unwrap();
        generate(&root, &out, Some(&pass)).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----"));
        let opened = ReleaseKey::from_encrypted_pem(&text, "a test passphrase only").unwrap();
        assert_eq!(open_key(&out, Some(&pass), &[&root]).unwrap().public_key(), opened.public_key());

        // An existing file is never replaced, whatever the passphrase.
        let refused = generate(&root, &out, Some(&pass)).unwrap_err();
        assert!(refused.0.contains("already exists"), "{refused}");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), text);

        // A passphrase file inside the checkout is refused, as a key file is.
        let inside = root.join("xtask").join("passphrase.txt");
        assert!(generate(&root, &folder.path().join("other.pem"), Some(&inside))
            .unwrap_err()
            .0
            .contains("must be outside"));
    }

    #[test]
    fn a_key_file_that_does_not_reopen_is_deleted() {
        let folder = util::TempDir::new("xtask-write-key-").unwrap();
        let out = folder.path().join("key.pem");
        let key = write_key(&out, "a test passphrase only").unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        let opened = ReleaseKey::from_encrypted_pem(&text, "a test passphrase only").unwrap();
        assert_eq!(opened.public_key(), key.public_key());
        // A file that does not open again (reopened here with another passphrase, standing in
        // for a damaged write) is refused and deleted.
        let broken = folder.path().join("broken.pem");
        let refused = write_and_reopen(&broken, "a test passphrase only", "another passphrase").unwrap_err();
        assert!(
            refused.0.contains("does not open again") && refused.0.contains("it was deleted"),
            "{refused}"
        );
        assert!(!broken.exists());
    }
}
