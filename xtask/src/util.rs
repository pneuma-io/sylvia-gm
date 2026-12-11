//! Small shared pieces: errors, hashes, JSON forms, git, processes and files.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// A release input or assembled byte that is not safe and coherent, or a step that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// Returns `Err(Error(format!(...)))`.
#[macro_export]
macro_rules! fail {
    ($($arg:tt)*) => { return Err($crate::util::Error(format!($($arg)*))) };
}

/// An error with a fixed text.
pub(crate) fn error(text: impl Into<String>) -> Error {
    Error(text.into())
}

/// Adds the file name to an I/O error.
pub(crate) trait Context<T> {
    fn context(self, what: impl fmt::Display) -> Result<T>;
}

impl<T, E: fmt::Display> Context<T> for std::result::Result<T, E> {
    fn context(self, what: impl fmt::Display) -> Result<T> {
        self.map_err(|error| Error(format!("{what}: {error}")))
    }
}

pub(crate) fn sha256(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}

pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path).context(path.display())?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer).context(path.display())?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(hex::encode(digest.finalize()))
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).context(path.display())
}

pub(crate) fn read_text(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).context(path.display())
}

pub(crate) fn write(path: &Path, raw: impl AsRef<[u8]>) -> Result<()> {
    std::fs::write(path, raw).context(path.display())
}

pub(crate) fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&read(path)?).context(path.display())
}

pub(crate) fn parse_json(raw: &[u8], label: &str) -> Result<Value> {
    serde_json::from_slice(raw).context(label)
}

/// Every object's keys in sorted order, recursively (`json.dumps(sort_keys=True)`).
pub(crate) fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                out.insert(key.clone(), sorted(&map[key]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// Compact sorted JSON, non-ASCII kept, with a final newline.
pub(crate) fn canonical_json(value: &Value) -> Vec<u8> {
    let mut raw = serde_json::to_vec(&sorted(value)).expect("JSON values serialise");
    raw.push(b'\n');
    raw
}

/// `json.dumps(value, indent=2, ensure_ascii=False) + "\n"`, keys in their own order.
pub(crate) fn pretty_json(value: &Value) -> Vec<u8> {
    let mut raw = serde_json::to_vec_pretty(value).expect("JSON values serialise");
    raw.push(b'\n');
    raw
}

/// [`pretty_json`] with every non-ASCII character escaped (`ensure_ascii=True`, the default).
pub(crate) fn pretty_json_ascii(value: &Value) -> Vec<u8> {
    let text = String::from_utf8(pretty_json(value)).expect("serde_json writes UTF-8");
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii() {
            out.push(character);
        } else {
            let mut units = [0u16; 2];
            for unit in character.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out.into_bytes()
}

/// The case-free form of the names these tools sort and compare: lower case, with the German
/// sharp s folded to "ss".
pub(crate) fn casefold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss")
}

/// Names sorted as `sorted(names, key=str.casefold)` sorts them (a stable sort).
pub(crate) fn sort_casefold(names: &mut [String]) {
    names.sort_by_cached_key(|name| casefold(name));
}

/// `Path.as_posix()` of a relative path.
pub(crate) fn posix(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Every regular file under `root`, as sorted relative POSIX paths; links are left out.
pub(crate) fn files_under(root: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).context(folder.display())? {
            let entry = entry.context(folder.display())?;
            let kind = entry.file_type().context(entry.path().display())?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                found.push(posix(entry.path().strip_prefix(root).expect("under the root")));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// `os.path.abspath`: absolute and lexically normalised, without touching the file system.
pub(crate) fn absolute(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().expect("a current folder").join(path)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// A real file at exactly this path: no link, and no linked folder on the way to it.
pub(crate) fn regular_file(path: &Path, label: &str) -> Result<PathBuf> {
    let absolute = absolute(path);
    let metadata =
        std::fs::symlink_metadata(&absolute).map_err(|_| error(format!("{label} cannot be read")))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        fail!("{label} is not a regular file at its own path");
    }
    for ancestor in absolute.ancestors().skip(1) {
        if ancestor.parent().is_none() {
            break;
        }
        if std::fs::symlink_metadata(ancestor).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            fail!("{label} is not a regular file at its own path");
        }
    }
    Ok(absolute)
}

/// The repository root: the parent of this crate's folder.
pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask sits in the repository").to_path_buf()
}

/// `git <arguments>` in `root`, its standard output as text.
pub(crate) fn git(root: &Path, arguments: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|_| error(format!("git {} failed", arguments[0])))?;
    if !output.status.success() {
        fail!("git {} failed", arguments[0]);
    }
    String::from_utf8(output.stdout).map_err(|_| error(format!("git {} wrote non-UTF-8", arguments[0])))
}

/// Runs a command, echoing it, and fails on a non-zero exit.
pub(crate) fn run(command: &mut Command) -> Result<()> {
    eprintln!("+ {}", describe(command));
    let status = command.status().map_err(|e| error(format!("{} could not start: {e}", program(command))))?;
    if !status.success() {
        fail!("{} failed ({status})", describe_short(command));
    }
    Ok(())
}

/// Runs a command and returns its trimmed standard output.
pub(crate) fn capture(command: &mut Command) -> Result<String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| error(format!("{} could not start: {e}", program(command))))?;
    if !output.status.success() {
        fail!(
            "{} failed ({}): {}",
            describe_short(command),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn program(command: &Command) -> String {
    command.get_program().to_string_lossy().into_owned()
}

fn describe(command: &Command) -> String {
    std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

fn describe_short(command: &Command) -> String {
    let mut parts = std::iter::once(command.get_program()).chain(command.get_args());
    let first = parts.next().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    match parts.next() {
        Some(second) => format!("{first} {}", second.to_string_lossy()),
        None => first,
    }
}

/// `shutil.which(name)` on this process's PATH.
pub(crate) fn which(name: &str) -> Option<PathBuf> {
    which_in(name, &std::env::var_os("PATH")?)
}

/// The first executable `name` on `path` (on Windows, also with each PATHEXT extension).
pub(crate) fn which_in(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .map(str::to_owned)
            .collect()
    } else {
        vec![String::new()]
    };
    for folder in std::env::split_paths(path) {
        for extension in &extensions {
            let candidate = folder.join(format!("{name}{extension}"));
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
pub(crate) fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(not(unix))]
pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).context(path.display())
}

#[cfg(not(unix))]
pub fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

/// A new folder with a random name under `parent` (`tempfile.mkdtemp(prefix=...)`).
pub(crate) fn temporary_folder(parent: &Path, prefix: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(parent).context(parent.display())?;
    for _ in 0..100 {
        let folder = parent.join(format!("{prefix}{}", random_hex(4)));
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => fail!("{}: {e}", folder.display()),
        }
    }
    fail!("no free temporary folder name under {}", parent.display())
}

/// A temporary folder that is removed when dropped.
pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub(crate) fn new(prefix: &str) -> Result<Self> {
        Ok(Self(temporary_folder(&std::env::temp_dir(), prefix)?))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `bytes` random bytes as lower-case hex (`secrets.token_hex`).
pub(crate) fn random_hex(bytes: usize) -> String {
    let mut raw = vec![0u8; bytes];
    getrandom::getrandom(&mut raw).expect("the system random source");
    hex::encode(raw)
}

/// The home folder.
pub(crate) fn home() -> PathBuf {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Writes `raw` to a new file `path`, refusing to replace one (`open(path, "xb")`).
pub(crate) fn write_new(path: &Path, raw: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file =
        std::fs::OpenOptions::new().write(true).create_new(true).open(path).context(path.display())?;
    file.write_all(raw).context(path.display())
}

/// Copies a file, creating its parent folders.
pub(crate) fn copy_file(source: &Path, target: &Path) -> Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).context(parent.display())?;
    }
    std::fs::copy(source, target).with_context_of(source, target)?;
    Ok(())
}

trait CopyContext<T> {
    fn with_context_of(self, source: &Path, target: &Path) -> Result<T>;
}

impl<T> CopyContext<T> for std::io::Result<T> {
    fn with_context_of(self, source: &Path, target: &Path) -> Result<T> {
        self.map_err(|e| error(format!("copying {} to {}: {e}", source.display(), target.display())))
    }
}

/// Hex digits only, exactly `length` of them.
pub(crate) fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `textwrap.fill(text, width, break_on_hyphens=False, break_long_words=False)` for text whose
/// words are separated by single spaces.
pub(crate) fn fill(text: &str, width: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if line.is_empty() {
            line.push_str(word);
        } else if line.chars().count() + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(std::mem::take(&mut line));
            line.push_str(word);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_json_sorts_keys_compactly() {
        let value = json!({"b": 1, "a": {"d": [2, {"z": 0, "y": "é"}], "c": null}});
        assert_eq!(
            canonical_json(&value),
            "{\"a\":{\"c\":null,\"d\":[2,{\"y\":\"é\",\"z\":0}]},\"b\":1}\n".as_bytes()
        );
    }

    #[test]
    fn pretty_json_matches_python_indent_two() {
        let value = json!({"b": [], "a": {"x": [1, 2]}, "e": "é"});
        assert_eq!(
            String::from_utf8(pretty_json(&value)).unwrap(),
            "{\n  \"b\": [],\n  \"a\": {\n    \"x\": [\n      1,\n      2\n    ]\n  },\n  \"e\": \"é\"\n}\n"
        );
        assert!(String::from_utf8(pretty_json_ascii(&value)).unwrap().contains("\"\\u00e9\""));
    }

    #[test]
    fn fill_wraps_greedily_without_breaking_words() {
        assert_eq!(fill("aa bb cc", 5), "aa bb\ncc");
        assert_eq!(fill("a verylongword b", 4), "a\nverylongword\nb");
        assert_eq!(fill("x", 96), "x");
    }

    #[test]
    fn casefold_sorting_is_stable() {
        let mut names = vec!["b".to_owned(), "A".to_owned(), "a".to_owned()];
        sort_casefold(&mut names);
        assert_eq!(names, ["A", "a", "b"]);
    }
}
