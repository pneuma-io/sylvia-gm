//! The account runtimes' child processes: how Claude Code and the Codex App Server are started
//! and talked to, and the path lookups both runtimes share.
//!
//! - **Starting.** Only the environment the caller builds reaches the child; its standard error
//!   is discarded, and on Windows it gets no console window (`CREATE_NO_WINDOW`). A Claude Code
//!   child on Linux dies with the owner ([`Spawn::dies_with_owner`]).
//! - **Text-mode pipes.** Both pipes carry UTF-8 text. A frame written is ASCII-escaped JSON and
//!   a newline, written as the platform's line separator (`"\r\n"` on Windows). Reading
//!   translates `"\r\n"` and `"\r"` to `"\n"` ([`TextLines`]). Each read from the pipe (up to
//!   8 KiB) is decoded as a whole, so a byte that is not UTF-8 fails the lines read with it
//!   as well.
//! - **Stopping.** `SIGTERM` (or `TerminateProcess` on Windows), a wait of up to 3 seconds,
//!   then a kill and another wait ([`stop`]).
//! - **Captured runs.** Output captured and decoded with replacement ([`run_captured`]): the
//!   child inherits the owner's standard input and is killed when the timeout passes.

#[cfg(target_os = "linux")]
mod linux;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use sylvia_base::Json;

/// What to start, and how.
pub struct Spawn<'a> {
    pub program: &'a OsString,
    pub arguments: &'a [OsString],
    pub workspace: &'a Path,
    /// The child's whole environment.
    pub environment: &'a [(OsString, OsString)],
    /// On Linux, the child is killed when the owner process dies.
    pub dies_with_owner: bool,
}

/// No console window for the child on Windows.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// Windows' process creation flag that opens no console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Start a child with piped input and output, standard error discarded, in `workspace` with only
/// the given environment.
pub fn spawn(spawn: &Spawn) -> io::Result<Child> {
    let mut command = Command::new(spawn.program);
    command
        .args(spawn.arguments)
        .current_dir(spawn.workspace)
        .env_clear()
        .envs(spawn.environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_console(&mut command);
    #[cfg(target_os = "linux")]
    if spawn.dies_with_owner {
        linux::die_with_owner(&mut command);
        return linux::spawn_from_owner_thread(command);
    }
    command.spawn()
}

/// The line separator text mode writes for `"\n"`.
pub const LINE_SEPARATOR: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// One protocol frame as text mode writes it: ASCII-escaped JSON and a translated newline.
pub fn frame(message: &Json) -> Vec<u8> {
    let mut text = sylvia_base::json::dumps(message, sylvia_base::json::Dump::DEFAULT);
    text.push_str(LINE_SEPARATOR);
    text.into_bytes()
}

/// A text-mode reader: each read decoded as strict UTF-8, with universal newlines.
pub struct TextLines<R> {
    reader: BufReader<R>,
    /// Bytes of a character split across reads.
    pending: Vec<u8>,
    /// A `"\r"` at the end of a read, which may start a `"\r\n"`.
    pending_cr: bool,
    /// Decoded, translated text not yet returned.
    text: String,
    ended: bool,
}

/// Why a line could not be read.
#[derive(Debug)]
pub enum LineError {
    /// The read failed.
    Io(io::Error),
    /// The bytes were not UTF-8.
    Decode,
}

impl<R: Read> TextLines<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            pending: Vec::new(),
            pending_cr: false,
            text: String::new(),
            ended: false,
        }
    }

    /// Newline translation over one decoded piece.
    fn translate(&mut self, mut piece: String, last: bool) {
        if std::mem::take(&mut self.pending_cr) {
            piece.insert(0, '\r');
        }
        if !last && piece.ends_with('\r') {
            piece.pop();
            self.pending_cr = true;
        }
        self.text.push_str(&piece.replace("\r\n", "\n").replace('\r', "\n"));
    }

    /// One read from the pipe, decoded. `false` at the end of the stream.
    fn fill(&mut self) -> Result<bool, LineError> {
        if self.ended {
            return Ok(false);
        }
        let chunk = self.reader.fill_buf().map_err(LineError::Io)?.to_vec();
        self.reader.consume(chunk.len());
        if chunk.is_empty() {
            self.ended = true;
            if !self.pending.is_empty() {
                return Err(LineError::Decode);
            }
            self.translate(String::new(), true);
            return Ok(false);
        }
        self.pending.extend_from_slice(&chunk);
        let bytes = std::mem::take(&mut self.pending);
        let decoded = match std::str::from_utf8(&bytes) {
            Ok(text) => text.to_owned(),
            Err(error) if error.error_len().is_none() => {
                // A character split across reads waits for the rest.
                self.pending = bytes[error.valid_up_to()..].to_vec();
                std::str::from_utf8(&bytes[..error.valid_up_to()]).expect("valid prefix").to_owned()
            }
            Err(_) => return Err(LineError::Decode),
        };
        self.translate(decoded, false);
        Ok(true)
    }

    /// The next line ending in `"\n"` (translated), or the text left at the
    /// end of the stream without one; `None` at the end. With a `limit`, at most that many
    /// characters.
    pub fn read_line(&mut self, limit: Option<usize>) -> Result<Option<String>, LineError> {
        loop {
            let newline = self.text.find('\n').map(|index| index + 1);
            let limited = limit.and_then(|limit| self.text.char_indices().nth(limit).map(|(index, _)| index));
            let end = match (newline, limited) {
                (Some(newline), Some(limited)) => Some(newline.min(limited)),
                (newline, limited) => newline.or(limited),
            };
            if let Some(end) = end {
                return Ok(Some(self.text.drain(..end).collect()));
            }
            if !self.fill()? {
                return Ok((!self.text.is_empty()).then(|| std::mem::take(&mut self.text)));
            }
        }
    }
}

/// Whether a child has exited, without waiting.
pub fn exited(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

fn wait_for(child: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => return None,
        }
    }
}

/// `SIGTERM`, or `TerminateProcess` on Windows.
pub fn terminate(child: &mut Child) {
    #[cfg(target_os = "linux")]
    {
        if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = child.kill();
    }
}

/// Terminate, wait up to 3 seconds, then kill and wait up to 3 seconds more.
pub fn stop(child: &mut Child) {
    if exited(child) {
        return;
    }
    terminate(child);
    if wait_for(child, Duration::from_secs(3)).is_none() {
        let _ = child.kill();
        let _ = wait_for(child, Duration::from_secs(3));
    }
}

/// What a captured run gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// The exit code; `None` for a child ended by a signal.
    pub code: Option<i32>,
    /// Standard output decoded as UTF-8 with replacement, newlines translated.
    pub stdout: String,
}

/// How a captured run failed: it could not start or read, or it timed out.
#[derive(Debug)]
pub enum RunError {
    Start(io::Error),
    Timeout,
}

/// Text mode's reading of a whole output: decoded with replacement, `"\r\n"` and `"\r"`
/// translated to `"\n"`.
pub fn decode_output(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n")
}

/// Run a command to completion with its output captured, killing it when `timeout` passes.
pub fn run_captured(
    program: &OsString,
    arguments: &[OsString],
    environment: &[(OsString, OsString)],
    timeout: Duration,
) -> Result<Captured, RunError> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    let mut child = command.spawn().map_err(RunError::Start)?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let Some(status) = wait_for(&mut child, timeout) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(RunError::Timeout);
    };
    let output = stdout.join().unwrap_or_default();
    let _ = stderr.join();
    Ok(Captured { code: status.code(), stdout: decode_output(&output) })
}

/// The process's environment; on Windows the names are upper-cased.
pub fn process_environment() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .map(|(name, value)| {
            if cfg!(windows) {
                (OsString::from(name.to_string_lossy().to_uppercase()), value)
            } else {
                (name, value)
            }
        })
        .collect()
}

/// Set a variable; an existing name keeps its place.
pub fn set_variable(environment: &mut Vec<(OsString, OsString)>, name: &str, value: impl Into<OsString>) {
    let value = value.into();
    match environment.iter_mut().find(|(existing, _)| existing == name) {
        Some(slot) => slot.1 = value,
        None => environment.push((OsString::from(name), value)),
    }
}

/// The variables whose lower-cased names are in `allowed`.
pub fn allowed_variables(source: &[(OsString, OsString)], allowed: &[&str]) -> Vec<(OsString, OsString)> {
    source
        .iter()
        .filter(|(name, _)| name.to_str().is_some_and(|name| allowed.contains(&name.to_lowercase().as_str())))
        .cloned()
        .collect()
}

/// Finds a bare command name on `PATH` (and `PATHEXT` on Windows) as given.
pub fn which(command: &str, path: Option<&OsStr>, pathext: Option<&str>) -> Option<PathBuf> {
    let path = match path {
        Some(path) => path.to_owned(),
        // The platform's default search path.
        None if cfg!(windows) => OsString::from(".;C:\\bin"),
        None => OsString::from("/bin:/usr/bin"),
    };
    if path.is_empty() {
        return None;
    }
    // Every entry as written, empty ones and quotes included (`split_paths` would strip quotes
    // on Windows).
    let mut directories: Vec<PathBuf> = split_on_pathsep(&path);
    if cfg!(windows) && std::env::var_os("NoDefaultCurrentDirectoryInExePath").is_none() {
        // `NeedCurrentDirectoryForExePath`: the current folder comes first.
        directories.insert(0, PathBuf::from("."));
    }
    let files: Vec<String> = if cfg!(windows) {
        let source =
            pathext.filter(|text| !text.is_empty()).unwrap_or(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.WS;.MSC");
        let extensions: Vec<String> = source
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(|ext| ext.trim_end_matches('.').to_owned())
            .collect();
        let mut files: Vec<String> = extensions.iter().map(|ext| format!("{command}{ext}")).collect();
        let upper = command.to_uppercase();
        if extensions.iter().any(|ext| upper.ends_with(&ext.to_uppercase())) {
            files.insert(0, command.to_owned());
        }
        files
    } else {
        vec![command.to_owned()]
    };
    let mut seen = BTreeSet::new();
    for directory in directories {
        let normal = if cfg!(windows) {
            directory.to_string_lossy().to_lowercase().replace('/', "\\")
        } else {
            directory.to_string_lossy().into_owned()
        };
        if !seen.insert(normal) {
            continue;
        }
        for file in &files {
            let name = directory.join(file);
            if executable_file(&name) {
                return Some(name);
            }
        }
    }
    None
}

fn split_on_pathsep(path: &OsStr) -> Vec<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_bytes()
            .split(|byte| *byte == b':')
            .map(|entry| PathBuf::from(OsStr::from_bytes(entry)))
            .collect()
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().split(';').map(PathBuf::from).collect()
    }
}

/// It exists, may be executed, and is not a folder.
fn executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else { return false };
    // On Windows anything that exists may be executed.
    #[cfg(target_os = "linux")]
    let allowed = rustix::fs::access(path, rustix::fs::Access::EXISTS | rustix::fs::Access::EXEC_OK).is_ok();
    #[cfg(not(target_os = "linux"))]
    let allowed = true;
    allowed && !metadata.is_dir()
}

/// The absolute path, with links resolved where the path exists, and on Windows without the
/// `\\?\` prefix `canonicalize` adds.
pub fn resolve_path(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_owned());
    if cfg!(windows) {
        let text = resolved.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(data: &[u8], limit: Option<usize>) -> Vec<Result<String, String>> {
        let mut reader = TextLines::new(data);
        let mut out = Vec::new();
        loop {
            match reader.read_line(limit) {
                Ok(Some(line)) => out.push(Ok(line)),
                Ok(None) => return out,
                Err(error) => {
                    out.push(Err(format!("{error:?}")));
                    return out;
                }
            }
        }
    }

    #[test]
    fn universal_newlines_as_text_mode_reads_them() {
        assert_eq!(
            lines(b"a\nb\r\nc\rd", None),
            vec![Ok("a\n".into()), Ok("b\n".into()), Ok("c\n".into()), Ok("d".into())]
        );
        assert_eq!(
            lines("\u{e9}t\u{e9}\n".as_bytes(), Some(2)),
            vec![Ok("\u{e9}t".into()), Ok("\u{e9}\n".into())]
        );
        assert_eq!(lines(b"\xff\n", None), vec![Err("Decode".into())]);
        // The bad byte fails the whole read it arrived in.
        assert_eq!(lines(b"ok\n\xff\n", None), vec![Err("Decode".into())]);
    }

    #[test]
    fn frames_end_with_the_platform_separator() {
        assert_eq!(LINE_SEPARATOR, if cfg!(windows) { "\r\n" } else { "\n" });
        let frame = frame(&serde_json::json!({"type": "user", "text": "\u{e9}"}));
        assert_eq!(
            String::from_utf8(frame).unwrap(),
            format!("{{\"type\": \"user\", \"text\": \"\\u00e9\"}}{LINE_SEPARATOR}")
        );
        assert_eq!(decode_output(b"1\r\n2\r3\xff"), "1\n2\n3\u{fffd}");
    }
}
