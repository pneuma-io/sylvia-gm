//! `sylvia-compare`: prove that two Sylvia owners behave the same.
//!
//! One scripted session is run against an owner executable. Everything observable is recorded:
//! every reply on the command protocol, every request sent to the model (through a stand-in
//! service), the database afterwards and the files left in the data folder. The owner under test
//! must produce the same recording as the reference apart from the differences a session
//! declares (times, run-specific identifiers).
//!
//! ```text
//! sylvia-compare record --session FILE --out FOLDER --owner PROGRAM [--arg A]... [--env K=V]...
//! sylvia-compare check  --session FILE --reference RECORDING --owner PROGRAM [--arg A]... [--env K=V]...
//!                       [--work FOLDER] [--limit N] [--owner-version V]
//! sylvia-compare diff   --session FILE REFERENCE CANDIDATE [--limit N] [--owner-version V]
//! sylvia-compare groups --session FOLDER --reference FOLDER CANDIDATE... [--limit N] [--owner-version V]
//! ```
//!
//! `record` writes `FOLDER/<session name>.recording.json` and leaves the owner's data in
//! `FOLDER/<session name>.work`. `check` records into a scratch folder and compares with the
//! reference; it exits 1 when they differ. `groups` compares the recordings several checks left
//! and lists what changed across them; it judges nothing and exits 0. See `docs/rust-port/comparison-tool.md`.
//!
//! `--owner-version` is the product version the owner under test reports. `record` takes the
//! recordings' (`diff::REFERENCE_VERSION`); `check`, `browse`, `diff` and `groups` default to this build's.
//! A session names it as `${owner_version}`, and `check` maps it back to the reference's version
//! under the keys that carry it (`diff::map_product_version`). `record` given another version (a
//! re-recording) maps it back the same way before it writes the recording.

#![warn(unreachable_pub)]

mod owner;
mod scripted_owner;
mod session;
mod standin;
mod webui;

use owner::OwnerCommand;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;
use sylvia_compare::{diff, kinds};

fn main() -> ExitCode {
    // Started by a WebUI host as its owner (a `scripted_owner` session): see scripted_owner.rs.
    if let Some(rules) = std::env::var_os(scripted_owner::RULES_VARIABLE).filter(|value| !value.is_empty()) {
        return scripted_owner::serve(Path::new(&rules));
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("sylvia-compare: {message}");
            ExitCode::from(2)
        }
    }
}

#[derive(Default)]
struct Options {
    session: Option<PathBuf>,
    out: Option<PathBuf>,
    reference: Option<PathBuf>,
    work: Option<PathBuf>,
    owner: OwnerCommand,
    limit: usize,
    owner_version: Option<String>,
    positional: Vec<PathBuf>,
}

fn parse(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options { limit: 40, ..Options::default() };
    let mut index = 0;
    let value = |index: &mut usize| -> Result<String, String> {
        *index += 1;
        arguments.get(*index).cloned().ok_or(format!("{} needs a value", arguments[*index - 1]))
    };
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--session" => options.session = Some(value(&mut index)?.into()),
            "--out" => options.out = Some(value(&mut index)?.into()),
            "--reference" => options.reference = Some(value(&mut index)?.into()),
            "--work" => options.work = Some(value(&mut index)?.into()),
            "--owner" => options.owner.program = value(&mut index)?,
            "--arg" => options.owner.args.push(value(&mut index)?),
            "--env" => {
                let pair = value(&mut index)?;
                let (key, item) = pair.split_once('=').ok_or(format!("--env needs KEY=VALUE, got {pair}"))?;
                options.owner.env.push((key.to_owned(), item.to_owned()));
            }
            "--owner-version" => options.owner_version = Some(value(&mut index)?),
            "--limit" => {
                options.limit =
                    value(&mut index)?.parse().map_err(|_| "--limit needs a number".to_owned())?;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            path => options.positional.push(path.into()),
        }
        index += 1;
    }
    Ok(options)
}

fn run(arguments: &[String]) -> Result<ExitCode, String> {
    let Some(command) = arguments.first() else {
        return Err("expected record, check, diff or groups (see docs/rust-port/comparison-tool.md)".into());
    };
    let mut options = parse(&arguments[1..])?;
    options.owner.version = options.owner_version.clone().unwrap_or_else(|| {
        if command == "record" { diff::REFERENCE_VERSION } else { env!("CARGO_PKG_VERSION") }.to_owned()
    });
    let session_path = options.session.clone().ok_or("--session is required")?;
    if command == "groups" {
        return groups(&options, &session_path);
    }
    let session = session::load(&session_path)?;
    let rules = diff::Rules::defaults().merged(session.rules.clone());
    match command.as_str() {
        "record" => {
            require_owner(&options)?;
            refuse_scripted_owner(&session)?;
            let out = options.out.clone().ok_or("--out is required")?;
            std::fs::create_dir_all(&out)
                .map_err(|error| format!("could not create {}: {error}", out.display()))?;
            let recording =
                session::record(&session, &options.owner, &out.join(format!("{}.work", session.name)))?;
            let mut recording = diff::scrub(&recording, &session.rules)?;
            // A re-recording from a later owner (`--owner-version`, comparison-tool.md's
            // re-record procedure) keeps the reference's version, as `check` maps it.
            let mapped =
                diff::map_product_version(&mut recording, &options.owner.version, diff::REFERENCE_VERSION)?;
            if mapped > 0 {
                println!(
                    "rules: product_version mapped {mapped} value(s) from {} to {}",
                    options.owner.version,
                    diff::REFERENCE_VERSION
                );
            }
            let path = out.join(format!("{}.recording.json", session.name));
            write_recording(&path, &recording)?;
            if let Some(stopped) = recording.get("stopped").and_then(Json::as_str) {
                return Err(format!("{} did not run to the end: {stopped}", session.name));
            }
            println!("{}: {}", session.name, session.description);
            println!("recorded {} ({})", path.display(), summary(&recording));
            Ok(ExitCode::SUCCESS)
        }
        "check" => {
            require_owner(&options)?;
            refuse_scripted_owner(&session)?;
            let reference_path = options.reference.clone().ok_or("--reference is required")?;
            let reference = read_recording(&reference_path)?;
            let work = options.work.clone().unwrap_or_else(|| {
                std::env::temp_dir().join(format!("sylvia-compare-{}-{}", session.name, std::process::id()))
            });
            let candidate = session::record(&session, &options.owner, &work)?;
            write_recording(&work.join("candidate.recording.json"), &candidate)?;
            report(&session.name, &reference, &candidate, &rules, options.limit, &options.owner.version)
        }
        "browse" => {
            // A browser session against the host: every `run` step must exit 0.
            require_owner(&options)?;
            let work = options.work.clone().unwrap_or_else(|| {
                std::env::temp_dir().join(format!("sylvia-browse-{}-{}", session.name, std::process::id()))
            });
            let recording = session::record(&session, &options.owner, &work)?;
            write_recording(&work.join("browse.recording.json"), &recording)?;
            if let Some(stopped) = recording.get("stopped").and_then(Json::as_str) {
                return Err(format!("{} did not run to the end: {stopped}", session.name));
            }
            let mut failed = false;
            for step in recording["steps"].as_array().into_iter().flatten() {
                if let Some(problem) = step.get("expect_failed") {
                    failed = true;
                    println!("{}: step {} FAILED: {problem}", session.name, step["id"]);
                    continue;
                }
                let Some(argv) = step.get("run") else { continue };
                let exit = &step["exit"];
                if exit == &Json::from(0) {
                    println!("{}: {argv} passed", session.name);
                } else {
                    failed = true;
                    println!("{}: {argv} FAILED (exit {exit})", session.name);
                    for line in session::run_output(&work, step, 60).lines() {
                        println!("    {line}");
                    }
                }
            }
            Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
        }
        "diff" => {
            let [reference, candidate] = options.positional.as_slice() else {
                return Err("diff needs a reference recording and a candidate recording".into());
            };
            report(
                &session.name,
                &read_recording(reference)?,
                &read_recording(candidate)?,
                &rules,
                options.limit,
                &options.owner.version,
            )
        }
        other => Err(format!("unknown command {other}")),
    }
}

/// Differences are counted up to this many; only `--limit` of them are printed.
const COUNT_LIMIT: usize = 100_000;

fn require_owner(options: &Options) -> Result<(), String> {
    if options.owner.program.is_empty() {
        return Err("--owner is required".into());
    }
    Ok(())
}

fn summary(recording: &Json) -> String {
    let count = |key: &str| recording.get(key).and_then(Json::as_array).map_or(0, Vec::len);
    let tables =
        recording.pointer("/database/tables").and_then(Json::as_object).map_or(0, serde_json::Map::len);
    format!("{} steps, {} model requests, {} tables", count("steps"), count("model_requests"), tables)
}

fn report(
    name: &str,
    reference: &Json,
    candidate: &Json,
    rules: &diff::Rules,
    limit: usize,
    owner_version: &str,
) -> Result<ExitCode, String> {
    let mut candidate = candidate.clone();
    let mapped = diff::map_product_version(&mut candidate, owner_version, diff::REFERENCE_VERSION)?;
    if mapped > 0 {
        println!(
            "rules: product_version mapped {mapped} value(s) from {owner_version} to {}",
            diff::REFERENCE_VERSION
        );
    }
    let candidate = &candidate;
    let rulesets = kinds::ruleset_lines(reference, candidate);
    let dropped = |recording: &Json| diff::drop_row_8_headers(&mut recording.clone(), rules);
    let (from_reference, from_candidate) = (dropped(reference)?, dropped(candidate)?);
    if from_reference.headers + from_candidate.headers > 0 {
        println!(
            "rules: ignore_headers_row_8 dropped {} header(s) from {} model request(s) (reference {}/{}, candidate {}/{})",
            from_reference.headers + from_candidate.headers,
            from_reference.requests + from_candidate.requests,
            from_reference.headers,
            from_reference.requests,
            from_candidate.headers,
            from_candidate.requests,
        );
    }
    let folded = |recording: &Json| {
        let mut recording = recording.clone();
        // Names row 8 drops are not counted as folded.
        let _ = diff::drop_row_8_headers(&mut recording, rules);
        diff::fold_header_names(&mut recording, rules)
    };
    let (folded_reference, folded_candidate) = (folded(reference), folded(candidate));
    if folded_reference.headers + folded_candidate.headers > 0 {
        println!(
            "rules: header_name_case_row_40 compared {} header name(s) in {} model request(s) without case (reference {}/{}, candidate {}/{})",
            folded_reference.headers + folded_candidate.headers,
            folded_reference.requests + folded_candidate.requests,
            folded_reference.headers,
            folded_reference.requests,
            folded_candidate.headers,
            folded_candidate.requests,
        );
    }
    let reference = diff::normalise(reference, rules)?;
    let candidate = diff::normalise(candidate, rules)?;
    if diff::compare(&reference, &candidate, 1).is_empty() {
        println!("{name}: same ({})", summary(&candidate));
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(stopped) = candidate.get("stopped").and_then(Json::as_str) {
        println!("{name}: STOPPED EARLY, {stopped}");
    }
    // Count far past what is printed, so the number is the real amount of work left.
    let matched = kinds::Matched::new(&reference, &candidate, COUNT_LIMIT)?;
    let differences = &matched.differences;
    let mut sections = std::collections::BTreeMap::<String, usize>::new();
    for difference in differences {
        let section = difference.pointer.split('/').nth(1).unwrap_or("").to_owned();
        *sections.entry(section).or_default() += 1;
    }
    let more = if differences.len() >= COUNT_LIMIT {
        format!("at least {COUNT_LIMIT}")
    } else {
        differences.len().to_string()
    };
    println!("{name}: DIFFERENT, {more} differences {sections:?}");
    let kinds = matched.kinds()?;
    let mut counts = std::collections::BTreeMap::<kinds::Kind, usize>::new();
    for kind in &kinds {
        *counts.entry(*kind).or_default() += 1;
    }
    let counts: Vec<String> = counts.iter().map(|(kind, count)| format!("{count} {}", kind.name())).collect();
    println!("{name}: {}", counts.join(", "));
    for ruleset in rulesets {
        println!("{name}: a campaign plays on {ruleset}");
    }
    // The most visible first, so a short list never leaves them out for stored rules.
    let mut sorted: Vec<_> = kinds.iter().zip(differences).collect();
    sorted.sort_by_key(|(kind, _)| **kind);
    for (kind, difference) in sorted.into_iter().take(limit) {
        println!(
            "  {}\n    kind: {}\n    reference: {}\n    candidate: {}",
            difference.pointer,
            kind.name(),
            difference.reference,
            difference.candidate
        );
    }
    Ok(ExitCode::from(1))
}

/// Compare each candidate recording with its session's reference again, and print the changes
/// they share. `sessions` is the folder of session files.
fn groups(options: &Options, sessions: &Path) -> Result<ExitCode, String> {
    let references = options.reference.as_ref().ok_or("--reference is required")?;
    let mut groups = kinds::Groups::default();
    for path in &options.positional {
        let mut candidate = read_recording(path)?;
        let name = candidate["session"].as_str().ok_or(format!("{} names no session", path.display()))?;
        let session = session::load(&sessions.join(format!("{name}.session.json")))?;
        let reference = read_recording(&references.join(format!("{name}.recording.json")))?;
        let rules = diff::Rules::defaults().merged(session.rules);
        diff::map_product_version(&mut candidate, &options.owner.version, diff::REFERENCE_VERSION)?;
        let rulesets = kinds::ruleset_lines(&reference, &candidate);
        let reference = diff::normalise(&reference, &rules)?;
        let candidate = diff::normalise(&candidate, &rules)?;
        let matched = kinds::Matched::new(&reference, &candidate, COUNT_LIMIT)?;
        groups.add(&session.name, rulesets, &matched)?;
    }
    print!("{}", groups.render(options.limit));
    Ok(ExitCode::SUCCESS)
}

fn read_recording(path: &Path) -> Result<Json, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{} is not a recording: {error}", path.display()))
}

fn write_recording(path: &Path, recording: &Json) -> Result<(), String> {
    // Indented by one space, UTF-8, stable: recordings are reviewed in pull requests, and a
    // wider indent triples their size.
    let options = Dump { indent: Some(1), ..Dump::INDENT2.ascii(false) };
    let mut text = json::dumps(recording, options);
    text.push('\n');
    std::fs::write(path, text).map_err(|error| format!("could not write {}: {error}", path.display()))
}

/// A `scripted_owner` session has no recording; it runs with `browse` only.
fn refuse_scripted_owner(session: &session::Session) -> Result<(), String> {
    if session.scripted_owner.is_some() {
        return Err(format!(
            "{} uses a scripted owner; run it with browse against the Rust host",
            session.name
        ));
    }
    Ok(())
}
