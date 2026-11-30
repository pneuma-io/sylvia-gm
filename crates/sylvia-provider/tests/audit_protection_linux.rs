//! Python test audit (lane 4): `test_protected_provider_settings.py`'s Linux key-file tests,
//! ported (Linux only, as the Python tests are). Each test seals with its own disposable key in a
//! state folder it creates (`KeyFile::in_state_folder`), so no real key is read or written; the
//! one test of the `XDG_STATE_HOME` rule points the environment at its own temporary folders.
#![cfg(target_os = "linux")]

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use sylvia_base::pybase64;
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::linux::KeyFile;
use sylvia_provider::config::protection::{
    protect_credentials, unprotect_credentials, PlatformSeal, Seal, UNAVAILABLE_MESSAGE,
};
use sylvia_provider::config::user_settings::{read_user_settings, write_user_settings};
use sylvia_provider::config::Data;

fn root(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sylvia-audit-keyfile-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The Python fixture `key_state`: a missing state folder, its key folder and key file.
fn key_state(root: &Path) -> (KeyFile, PathBuf, PathBuf) {
    let state = root.join("state");
    let folder = state.join("sylvia-gm");
    (KeyFile::in_state_folder(&state), folder.clone(), folder.join("credential-key"))
}

fn headers() -> Vec<(String, String)> {
    vec![("X-Private".into(), "synthetic-header".into())]
}

fn open(seal: &dyn Seal, envelope: &Data) -> Result<(String, Vec<(String, String)>), String> {
    unprotect_credentials(seal, envelope, true, &Environment::default()).map_err(|error| error.to_string())
}

fn data_of(envelope: &Data) -> String {
    envelope.get_str("data").unwrap().as_str().unwrap().to_owned()
}

fn with_data(envelope: &Data, data: &str) -> Data {
    let Data::Dict(pairs) = envelope else { unreachable!() };
    Data::Dict(
        pairs
            .iter()
            .map(|(key, value)| {
                (
                    key.clone(),
                    if key.as_str() == Some("data") { Data::Str(data.into()) } else { value.clone() },
                )
            })
            .collect(),
    )
}

/// Python's `_snapshot`: mode, inode, links, size, modification time and content.
fn snapshot(path: &Path) -> (u32, u64, u64, u64, i64, i64, Vec<String>, Vec<u8>) {
    let status = std::fs::symlink_metadata(path).unwrap();
    let (listing, content) = if status.file_type().is_symlink() {
        (Vec::new(), std::fs::read_link(path).unwrap().into_os_string().into_encoded_bytes())
    } else if status.is_file() {
        (Vec::new(), std::fs::read(path).unwrap())
    } else {
        (listing(path), Vec::new())
    };
    (
        status.mode(),
        status.ino(),
        status.nlink(),
        status.size(),
        status.mtime(),
        status.mtime_nsec(),
        listing,
        content,
    )
}

fn listing(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[test]
fn the_first_protect_creates_a_private_key_outside_the_settings() {
    let root = root("first");
    let (keys, folder, key) = key_state(&root);
    assert!(!folder.parent().unwrap().exists());
    let path = root.join("data").join("config.yaml");
    let document = Data::Dict(vec![(
        Data::Str("providers".into()),
        Data::Dict(vec![(
            Data::Str("openrouter".into()),
            Data::Dict(vec![
                (Data::Str("api_key".into()), Data::Str("synthetic-key".into())),
                (
                    Data::Str("headers".into()),
                    Data::Dict(vec![(
                        Data::Str("X-Private-Synthetic".into()),
                        Data::Str("synthetic-header".into()),
                    )]),
                ),
            ]),
        )]),
    )]);
    write_user_settings(&keys, &path, &document).unwrap();
    for created in [folder.parent().unwrap(), folder.as_path()] {
        assert!(std::fs::symlink_metadata(created).unwrap().is_dir());
        assert_eq!(mode(created), 0o700, "{}", created.display());
    }
    let status = std::fs::symlink_metadata(&key).unwrap();
    assert!(status.is_file() && mode(&key) == 0o600);
    assert_eq!((status.size(), status.nlink()), (32, 1));
    assert_eq!(status.uid(), effective_uid());
    assert_eq!(listing(&folder), ["credential-key"]);
    let secret = std::fs::read(&key).unwrap();
    let stored = std::fs::read(&path).unwrap();
    let hex: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    for value in [
        secret.clone(),
        hex.into_bytes(),
        pybase64::b64encode(&secret).into_bytes(),
        b"synthetic-key".to_vec(),
        b"X-Private-Synthetic".to_vec(),
        b"synthetic-header".to_vec(),
    ] {
        assert!(!contains(&stored, &value), "a secret in the settings file");
    }
    assert!(contains(&stored, b"protection: linux-user-key-file"));
    for entry in std::fs::read_dir(path.parent().unwrap()).unwrap() {
        assert_ne!(
            std::fs::metadata(entry.unwrap().path()).unwrap().ino(),
            status.ino(),
            "the key in the settings folder"
        );
    }
    let saved = read_user_settings(&keys, &path).unwrap();
    let envelope = saved
        .get_str("providers")
        .unwrap()
        .get_str("openrouter")
        .unwrap()
        .get_str("protected_credentials")
        .unwrap();
    assert_eq!(
        open(&keys, envelope).unwrap(),
        ("synthetic-key".to_owned(), vec![("X-Private-Synthetic".to_owned(), "synthetic-header".to_owned())])
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// `os.geteuid()`, without a `libc` dependency: the owner of a file this process creates.
fn effective_uid() -> u32 {
    let probe = std::env::temp_dir().join(format!("sylvia-audit-euid-{}", std::process::id()));
    std::fs::write(&probe, b"").unwrap();
    let uid = std::fs::metadata(&probe).unwrap().uid();
    std::fs::remove_file(&probe).unwrap();
    uid
}

#[test]
fn a_second_protect_keeps_the_key_and_uses_a_fresh_nonce() {
    let root = root("second");
    let (keys, _folder, key) = key_state(&root);
    let first = protect_credentials(&keys, "synthetic-key", &headers()).unwrap();
    let before = snapshot(&key);
    let second = protect_credentials(&keys, "synthetic-key", &headers()).unwrap();
    assert_eq!(snapshot(&key), before);
    assert_ne!(data_of(&first), data_of(&second));
    let nonce = |envelope: &Data| pybase64::b64decode_validate(&data_of(envelope)).unwrap()[..12].to_vec();
    assert_ne!(nonce(&first), nonce(&second));
    for envelope in [&first, &second] {
        assert_eq!(open(&keys, envelope).unwrap(), ("synthetic-key".to_owned(), headers()));
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn opening_without_a_key_is_unavailable_and_creates_nothing() {
    let root = root("no-key");
    let (keys, folder, key) = key_state(&root);
    let envelope = protect_credentials(&keys, "synthetic-key", &[]).unwrap();
    std::fs::remove_file(&key).unwrap();
    assert_eq!(open(&keys, &envelope).unwrap_err(), UNAVAILABLE_MESSAGE);
    assert!(listing(&folder).is_empty());
    let empty_state = root.join("empty-state");
    assert_eq!(open(&KeyFile::in_state_folder(&empty_state), &envelope).unwrap_err(), UNAVAILABLE_MESSAGE);
    assert!(std::fs::symlink_metadata(&empty_state).is_err());
    std::fs::remove_dir_all(&root).unwrap();
}

fn rewrite(key: &Path, content: &[u8]) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .custom_flags(0o400000 /* O_NOFOLLOW */)
        .open(key)
        .unwrap();
    file.write_all(content).unwrap();
}

#[test]
fn an_unsafe_key_file_is_refused_and_left_unchanged() {
    for unsafe_kind in ["group-readable", "other-readable", "short", "long", "symlink", "second-hard-link"] {
        let root = root(&format!("unsafe-{unsafe_kind}"));
        let (keys, folder, key) = key_state(&root);
        let envelope = protect_credentials(&keys, "synthetic-key", &[]).unwrap();
        match unsafe_kind {
            "group-readable" => {
                std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o640)).unwrap()
            }
            "other-readable" => {
                std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o604)).unwrap()
            }
            "short" => rewrite(&key, &std::fs::read(&key).unwrap()[..31]),
            "long" => rewrite(&key, &[std::fs::read(&key).unwrap(), vec![0]].concat()),
            "symlink" => {
                // The decoy holds the real key bytes, so only refusing the link prevents unlocking.
                let decoy = root.join("decoy-credential-key");
                std::fs::write(&decoy, std::fs::read(&key).unwrap()).unwrap();
                std::fs::set_permissions(&decoy, std::fs::Permissions::from_mode(0o600)).unwrap();
                std::fs::remove_file(&key).unwrap();
                std::os::unix::fs::symlink(&decoy, &key).unwrap();
            }
            _ => std::fs::hard_link(&key, root.join("second-credential-key-link")).unwrap(),
        }
        let before = snapshot(&key);
        let names = listing(&folder);
        let refused = protect_credentials(&keys, "synthetic-key", &[]).unwrap_err().to_string();
        assert!(
            refused.contains("protection failed") && !refused.contains("synthetic"),
            "{unsafe_kind}: {refused}"
        );
        assert_eq!(open(&keys, &envelope).unwrap_err(), UNAVAILABLE_MESSAGE, "{unsafe_kind}");
        assert_eq!(snapshot(&key), before, "{unsafe_kind}");
        assert_eq!(listing(&folder), names, "{unsafe_kind}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn an_interrupted_key_creation_is_finished_by_the_next_protect() {
    let root = root("interrupted");
    let (keys, folder, key) = key_state(&root);
    let envelope = protect_credentials(&keys, "synthetic-key", &[]).unwrap();
    let secret = std::fs::read(&key).unwrap();
    // A creation killed after publishing the key leaves its temporary as a second link.
    let leftover = folder.join(".credential-key-0123456789abcdef.tmp");
    std::fs::hard_link(&key, &leftover).unwrap();
    let unrelated = folder.join("credential-key.bak");
    std::fs::write(&unrelated, b"not a temporary").unwrap();
    assert_eq!(open(&keys, &envelope).unwrap_err(), UNAVAILABLE_MESSAGE);
    assert!(std::fs::symlink_metadata(&leftover).is_ok());
    protect_credentials(&keys, "synthetic-key", &[]).unwrap();
    assert_eq!(listing(&folder), ["credential-key", "credential-key.bak"]);
    assert_eq!(std::fs::read(&key).unwrap(), secret);
    assert_eq!(std::fs::symlink_metadata(&key).unwrap().nlink(), 1);
    assert_eq!(std::fs::read(&unrelated).unwrap(), b"not a temporary");
    assert_eq!(open(&keys, &envelope).unwrap().0, "synthetic-key");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_unsafe_key_folder_is_refused() {
    for unsafe_kind in ["group-writable", "other-writable", "symlink"] {
        let root = root(&format!("folder-{unsafe_kind}"));
        let (keys, folder, _key) = key_state(&root);
        let envelope = protect_credentials(&keys, "synthetic-key", &[]).unwrap();
        let checked = if unsafe_kind == "symlink" {
            let moved = root.join("moved-key-folder");
            std::fs::rename(&folder, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &folder).unwrap();
            moved
        } else {
            let wanted = if unsafe_kind == "group-writable" { 0o770 } else { 0o707 };
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(wanted)).unwrap();
            folder.clone()
        };
        let before = (snapshot(&folder), snapshot(&checked), snapshot(&checked.join("credential-key")));
        let names = listing(&checked);
        let refused = protect_credentials(&keys, "synthetic-key", &[]).unwrap_err().to_string();
        assert!(refused.contains("protection failed"), "{unsafe_kind}: {refused}");
        assert_eq!(open(&keys, &envelope).unwrap_err(), UNAVAILABLE_MESSAGE, "{unsafe_kind}");
        let after = (snapshot(&folder), snapshot(&checked), snapshot(&checked.join("credential-key")));
        assert_eq!(after, before, "{unsafe_kind}");
        assert_eq!(listing(&checked), names, "{unsafe_kind}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn a_tampered_envelope_is_unavailable() {
    let root = root("tampered");
    let (keys, _folder, _key) = key_state(&root);
    let envelope = protect_credentials(&keys, "synthetic-key", &headers()).unwrap();
    for part in ["nonce", "ciphertext", "tag", "truncated"] {
        let mut sealed = pybase64::b64decode_validate(&data_of(&envelope)).unwrap();
        match part {
            "truncated" => sealed.truncate(27),
            "nonce" => sealed[0] ^= 1,
            "ciphertext" => sealed[12] ^= 1,
            _ => {
                let last = sealed.len() - 1;
                sealed[last] ^= 1;
            }
        }
        let tampered = with_data(&envelope, &pybase64::b64encode(&sealed));
        assert_eq!(open(&keys, &tampered).unwrap_err(), UNAVAILABLE_MESSAGE, "{part}");
        assert_eq!(open(&keys, &envelope).unwrap().0, "synthetic-key");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// The only test here that reads the environment (`PlatformSeal` is `KeyFile::current()`).
#[test]
fn the_state_folder_honours_only_an_absolute_xdg_state_home() {
    let root = root("xdg");
    let absolute = root.join("absolute-state");
    std::env::set_var("XDG_STATE_HOME", &absolute);
    protect_credentials(&PlatformSeal, "synthetic-key", &[]).unwrap();
    assert!(absolute.join("sylvia-gm").join("credential-key").is_file());
    let home = root.join("home");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_current_dir(&root).unwrap();
    std::env::set_var("XDG_STATE_HOME", "relative-state");
    let envelope = protect_credentials(&PlatformSeal, "synthetic-key", &[]).unwrap();
    assert!(std::fs::symlink_metadata(root.join("relative-state")).is_err());
    let fallback = home.join(".local").join("state").join("sylvia-gm");
    for created in [home.join(".local"), home.join(".local").join("state"), fallback.clone()] {
        assert_eq!(mode(&created), 0o700, "{}", created.display());
    }
    assert!(fallback.join("credential-key").is_file());
    std::env::remove_var("XDG_STATE_HOME");
    assert_eq!(open(&PlatformSeal, &envelope).unwrap().0, "synthetic-key");
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn concurrent_first_use_ends_with_one_key() {
    let root = root("concurrent");
    let (_keys, folder, _key) = key_state(&root);
    let state = root.join("state");
    let workers = 8;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(workers));
    let handles: Vec<_> = (0..workers)
        .map(|index| {
            let (barrier, state) = (barrier.clone(), state.clone());
            std::thread::spawn(move || {
                barrier.wait();
                protect_credentials(&KeyFile::in_state_folder(&state), &format!("synthetic-key-{index}"), &[])
                    .map_err(|error| error.to_string())
            })
        })
        .collect();
    let envelopes: Vec<Data> = handles.into_iter().map(|handle| handle.join().unwrap().unwrap()).collect();
    assert_eq!(listing(&folder), ["credential-key"]);
    let keys = KeyFile::in_state_folder(&state);
    for (index, envelope) in envelopes.iter().enumerate() {
        assert_eq!(open(&keys, envelope).unwrap(), (format!("synthetic-key-{index}"), Vec::new()));
    }
    std::fs::remove_dir_all(&root).unwrap();
}
