//! `cargo xtask browser-check`: the crates a browser page runs still compile for it.
//!
//! A browser page's target lacks much of what the desktop has, so a change can break it while every
//! desktop build passes. This runs clippy for that target on the crates up to `sylvia-commands`.
//!
//! It needs no C compiler. SQLite and zlib are C, but clippy never links them, so this program
//! stands in for the compiler and the archiver and writes empty files where they would write
//! objects.
//!
//! It can't show that the page runs. Starting a thread or a process, locking a file and reading the
//! process id all compile for this target and fail when called; only the built page's own test
//! finds those.

use std::path::Path;
use std::process::Command;

use crate::util::{capture, error, Context, Result};

const TARGET: &str = "wasm32-wasip1";

/// The top of the crates the page runs; clippy checks every workspace crate below it too.
const CRATE: &str = "sylvia-commands";

/// Set for the build scripts, which start this program as their C compiler and archiver.
const STAND_IN: &str = "SYLVIA_XTASK_C_STAND_IN";

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if !arguments.is_empty() {
        eprintln!("usage: cargo xtask browser-check");
        return 2;
    }
    match check(root) {
        Ok(()) => {
            println!("browser-check: {CRATE} and the crates below it compile for {TARGET}");
            0
        }
        Err(problem) => {
            eprintln!("browser-check: {problem}");
            1
        }
    }
}

fn check(root: &Path) -> Result<()> {
    installed()?;
    let program = std::env::current_exe().context("this program's path")?;
    let status = Command::new("cargo")
        .current_dir(root)
        .args(["clippy", "--locked", "--target", TARGET, "-p", CRATE, "--", "-D", "warnings"])
        .env("CC_wasm32_wasip1", &program)
        .env("AR_wasm32_wasip1", &program)
        .env(STAND_IN, "1")
        .status()
        .context("cargo clippy")?;
    if status.success() {
        Ok(())
    } else {
        Err(error(format!(
            "a crate the browser page runs doesn't compile for {TARGET}. Keep what a page doesn't have (Tokio's \
             thread pool, processes and sockets, Unix or Windows file calls) above {CRATE}, or give that \
             target its own way"
        )))
    }
}

/// `rust-toolchain.toml` lists the target, so rustup downloads it by itself, but not for a toolchain
/// chosen with `RUSTUP_TOOLCHAIN` or `cargo +name`.
fn installed() -> Result<()> {
    let folder = capture(Command::new("rustc").args(["--print", "target-libdir", "--target", TARGET]))?;
    if Path::new(folder.trim()).is_dir() {
        return Ok(());
    }
    Err(error(format!("this toolchain doesn't have {TARGET}: run `rustup target add {TARGET}`")))
}

/// When a build script started this program as its C compiler or archiver: the exit code, after
/// writing the empty output it was asked for.
pub(crate) fn stand_in(arguments: &[String]) -> Option<i32> {
    std::env::var_os(STAND_IN)?;
    let Some(output) = output_of(arguments) else { return Some(0) };
    Some(match std::fs::write(output, []) {
        Ok(()) => 0,
        Err(problem) => {
            eprintln!("{output}: {problem}");
            1
        }
    })
}

/// The file a compiler (`-o FILE`) or an archiver (`cq FILE.a OBJECTS`) is asked to write.
fn output_of(arguments: &[String]) -> Option<&str> {
    let after_o = arguments.iter().position(|argument| argument == "-o").map(|index| index + 1);
    match after_o {
        Some(index) => arguments.get(index).map(String::as_str),
        None => arguments
            .iter()
            .find(|argument| Path::new(argument).extension().is_some_and(|extension| extension == "a"))
            .map(String::as_str),
    }
}

#[cfg(test)]
mod tests {
    use super::output_of;

    fn output(arguments: &[&str]) -> Option<String> {
        let arguments: Vec<String> = arguments.iter().map(|&argument| argument.to_owned()).collect();
        output_of(&arguments).map(str::to_owned)
    }

    #[test]
    fn the_stand_in_finds_the_file_it_must_write() {
        assert_eq!(
            output(&["-O0", "-c", "sqlite3.c", "-o", "out/sqlite3.o"]).as_deref(),
            Some("out/sqlite3.o")
        );
        assert_eq!(output(&["cq", "out/libsqlite3.a", "a.o"]).as_deref(), Some("out/libsqlite3.a"));
        assert_eq!(output(&["s", "out/libsqlite3.a"]).as_deref(), Some("out/libsqlite3.a"));
        assert_eq!(output(&["--version"]), None);
    }
}
