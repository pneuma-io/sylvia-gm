//! The Builder's workspace file tools and its question widget.
//!
//! A file tool's arguments are checked and parsed into its struct
//! (`docs/architecture/tool-arguments.md`), and the path they name is checked by the guardrail
//! and resolved, before the tool runs. Paths in results and errors are this platform's spelling
//! (through `sylvia_app::path_guardrail::platform`), because the model reads them. A result's
//! `path` is then written relative to the workspace, and the workspace root in an error as
//! `[workspace]`.
//!
//! `web_search` is `super::web_search`.

use super::glob::rglob;
use super::pattern::SearchPattern;
use super::spec::{ToolHandler, ToolSpec, ToolsetName};
use crate::tool_args::NonEmpty;
use crate::tool_reply::Reply;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::builder_tools::{
    builder_tool_definitions, interview_tool_definitions, public_web_tool_definition,
};
use sylvia_app::path_guardrail::{platform, PathGuardrail};
use sylvia_app::workspace_files;
use sylvia_base::text::{repr, splitlines, splitlines_keepends};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::json_read::is_set;

/// The Builder's workspace: its resolved root and guardrail.
#[derive(Debug, Clone)]
pub struct Workspace {
    project_root: String,
    guardrail: Option<PathGuardrail>,
}

impl Workspace {
    /// `Path(project_root).resolve()`, with the guardrail when it is enabled.
    pub fn new(project_root: &Path, guardrail_enabled: bool) -> Self {
        let guardrail = PathGuardrail::new(project_root);
        let project_root = guardrail.allowed_root().to_owned();
        Self { project_root, guardrail: guardrail_enabled.then_some(guardrail) }
    }

    pub fn root(&self) -> &str {
        &self.project_root
    }

    /// The file `path` names, or the root when it names none; the guardrail's refusal otherwise.
    fn resolve(&self, path: Option<&str>, for_write: bool) -> Result<String, String> {
        let Some(path) = path else { return Ok(self.project_root.clone()) };
        match &self.guardrail {
            Some(guardrail) => guardrail
                .validate(path, for_write)
                .map(|resolved| resolved.to_string_lossy().into_owned())
                .map_err(|error| error.to_string()),
            None => {
                let joined = if platform::is_absolute(path) {
                    path.to_owned()
                } else {
                    platform::join(&self.project_root, path)
                };
                Ok(platform::resolve(&joined))
            }
        }
    }

    /// A result as the model reads it: its `path` relative to the workspace (dropped when it is
    /// outside), and the root in its `error` written `[workspace]`.
    fn project(&self, result: Json) -> Json {
        let root = self.root();
        let Json::Object(mut projected) = result else { return result };
        if let Some(Json::String(path)) = projected.get("path").cloned() {
            let absolute =
                if platform::is_absolute(&path) { path } else { platform::join(&platform::cwd(), &path) };
            match platform::relative_parts(&platform::resolve(&absolute), root) {
                Some(parts) if parts.is_empty() => {
                    projected.insert("path".into(), Json::from("."));
                }
                Some(parts) => {
                    projected.insert("path".into(), Json::from(parts.join("/")));
                }
                None => {
                    projected.shift_remove("path");
                }
            }
        }
        if let Some(Json::String(error)) = projected.get("error").cloned() {
            projected.insert("error".into(), Json::from(error.replace(root, "[workspace]")));
        }
        Json::Object(projected)
    }
}

fn map(pairs: Vec<(&str, Json)>) -> Json {
    Json::Object(pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

/// A failed file operation's text, as the model has always read it: `[Errno N] text: 'path'`.
fn os_error(error: &std::io::Error, path: &str) -> String {
    use std::io::ErrorKind;
    let (errno, text) = match error.kind() {
        ErrorKind::NotFound => (2, "No such file or directory".to_owned()),
        ErrorKind::PermissionDenied => (13, "Permission denied".to_owned()),
        ErrorKind::AlreadyExists => (17, "File exists".to_owned()),
        ErrorKind::NotADirectory => (20, "Not a directory".to_owned()),
        ErrorKind::IsADirectory => (21, "Is a directory".to_owned()),
        _ => return format!("{error}: {}", repr(path)),
    };
    format!("[Errno {errno}] {text}: {}", repr(path))
}

/// A file tool's arguments.
trait FileArguments: DeserializeOwned + 'static {
    /// Whether the tool changes the file it names; the guardrail guards more paths for that.
    const WRITES: bool;

    /// The workspace path the arguments name, if any.
    fn path(&self) -> Option<&str>;
}

#[derive(Deserialize)]
struct ReadFile {
    path: NonEmpty,
    offset: Option<i64>,
    limit: Option<i64>,
}

impl FileArguments for ReadFile {
    const WRITES: bool = false;
    fn path(&self) -> Option<&str> {
        Some(&self.path.0)
    }
}

/// `list[start:end]` bounds, for `start >= 0`; a negative `end` counts from the end.
fn slice_bounds(length: usize, start: i64, end: i64) -> (usize, usize) {
    let length = length as i64;
    let end = if end < 0 { (end + length).max(0) } else { end.min(length) };
    let start = start.min(length);
    (start as usize, end.max(start) as usize)
}

/// A file's lines, numbered, from the one-based line `offset` (1), at most `limit` (500, at
/// most 2000) of them.
fn read_file(ReadFile { offset, limit, .. }: ReadFile, file: &str, _root: &str) -> Reply {
    let data = match std::fs::read(file) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Reply::refused(vec![
                ("error", Json::from(format!("File not found: {file}"))),
                ("version", Json::from(workspace_files::MISSING_VERSION)),
            ])
        }
        Err(error) => return Reply::error(format!("Error reading file: {}", os_error(&error, file))),
    };
    let binary = || Reply::error(format!("Cannot read binary file: {file}"));
    if data[..data.len().min(1024)].contains(&0) {
        return binary();
    }
    let Ok(text) = std::str::from_utf8(&data) else { return binary() };
    let lines = splitlines_keepends(text);
    let total = lines.len();
    let start = offset.unwrap_or(1).saturating_sub(1).max(0);
    let end = start.saturating_add(limit.unwrap_or(500).min(2000)).min(total as i64);
    let (from, to) = slice_bounds(total, start, end);
    let selected = &lines[from..to];
    let content: String = selected.concat();
    let length = content.chars().count();
    if length > 100_000 {
        return Reply::error(format!(
            "File too large ({length} chars). Use offset/limit to read smaller chunks. Total lines: {total}."
        ));
    }
    let numbered: String =
        selected.iter().enumerate().map(|(index, line)| format!("{:6}|{line}", from + index + 1)).collect();
    Reply::done(vec![
        ("content", Json::from(numbered)),
        ("path", Json::from(file)),
        ("lines", Json::from(selected.len())),
        ("total_lines", Json::from(total)),
        ("version", Json::from(workspace_files::content_version(&data))),
    ])
}

fn workspace_error(error: &sylvia_domain::DomainError, prefix: &str) -> Reply {
    match error.python_class() {
        "StaleWorkspaceFileError" => Reply::coded("stale_file", error.message().to_owned()),
        "LiteralMatchError" => {
            let code = if error.message().starts_with("old_text was not found") {
                "text_not_found"
            } else {
                "text_not_unique"
            };
            Reply::coded(code, error.message().to_owned())
        }
        _ => Reply::error(format!("{prefix}: {}", error.message())),
    }
}

fn is_dir(path: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn exists(path: &str) -> bool {
    std::fs::metadata(path).is_ok()
}

#[derive(Deserialize)]
struct WriteFile {
    path: NonEmpty,
    content: NonEmpty,
    expected_version: Option<String>,
}

impl FileArguments for WriteFile {
    const WRITES: bool = true;
    fn path(&self) -> Option<&str> {
        Some(&self.path.0)
    }
}

/// An atomic save, refused over an outdated file version.
fn write_file(WriteFile { content, expected_version, .. }: WriteFile, file: &str, _root: &str) -> Reply {
    if is_dir(file) {
        return Reply::error(format!("Cannot write to a directory: {file}"));
    }
    match workspace_files::write_text(Path::new(file), &content.0, expected_version.as_deref()) {
        Ok(version) => Reply::done(vec![
            ("bytes_written", Json::from(content.0.len())),
            ("path", Json::from(file)),
            ("version", Json::from(version)),
        ]),
        Err(error) => workspace_error(&error, "Error writing file"),
    }
}

#[derive(Deserialize)]
struct EditFile {
    path: NonEmpty,
    old_text: NonEmpty,
    new_text: String,
    expected_version: String,
}

impl FileArguments for EditFile {
    const WRITES: bool = true;
    fn path(&self) -> Option<&str> {
        Some(&self.path.0)
    }
}

/// One unique literal replaced in an observed file.
fn edit_file(
    EditFile { old_text, new_text, expected_version, .. }: EditFile,
    file: &str,
    _root: &str,
) -> Reply {
    if expected_version.is_empty() {
        return Reply::coded("stale_file", "Read the file first and pass its version as expected_version.");
    }
    match workspace_files::edit_text(Path::new(file), &old_text.0, &new_text, Some(&expected_version)) {
        Ok((version, written)) => Reply::done(vec![
            ("bytes_written", Json::from(written)),
            ("path", Json::from(file)),
            ("version", Json::from(version)),
        ]),
        Err(error) => workspace_error(&error, "Error editing file"),
    }
}

#[derive(Deserialize)]
struct DeleteFile {
    path: NonEmpty,
    expected_version: String,
}

impl FileArguments for DeleteFile {
    const WRITES: bool = true;
    fn path(&self) -> Option<&str> {
        Some(&self.path.0)
    }
}

/// Only the observed version is deleted.
fn delete_file(DeleteFile { expected_version, .. }: DeleteFile, file: &str, _root: &str) -> Reply {
    if !exists(file) {
        return Reply::error(format!("File not found: {file}"));
    }
    if is_dir(file) {
        return Reply::error(format!("Cannot delete a directory: {file}"));
    }
    match workspace_files::delete_file(Path::new(file), Some(&expected_version)) {
        Ok(()) => Reply::done(vec![("path", Json::from(file))]),
        Err(error) => workspace_error(&error, "Error deleting file"),
    }
}

/// `str(path.relative_to(base))`, lexically, with the platform's separator.
fn relative(path: &Path, base: &Path) -> String {
    let separator = if cfg!(windows) { "\\" } else { "/" };
    let parts: Vec<String> = path
        .strip_prefix(base)
        .map(|rest| rest.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join(separator)
    }
}

const PURGE_PENDING: &str = ".builder-sources-purge-pending";

#[derive(Deserialize)]
struct SearchFiles {
    pattern: String,
    path: Option<String>,
    target: Option<Target>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Target {
    Files,
    Content,
}

impl FileArguments for SearchFiles {
    const WRITES: bool = false;
    /// An empty path is the workspace root, as no path is.
    fn path(&self) -> Option<&str> {
        self.path.as_deref().filter(|path| !path.is_empty())
    }
}

/// Files by glob, or lines by regular expression, under `search` (the workspace root when no
/// path is given).
fn search_files(SearchFiles { pattern, target, .. }: SearchFiles, search: &str, root: &str) -> Reply {
    let files = target != Some(Target::Content);
    let owner_internal = |path: &Path| {
        let text = path.to_string_lossy();
        platform::relative_parts(&text, root)
            .and_then(|parts| parts.first().map(|first| sylvia_base::text::casefold(first) == PURGE_PENDING))
            .unwrap_or(false)
    };
    let search_path = PathBuf::from(search);
    let error = |message: String| Reply::error(format!("Error searching files: {message}"));
    if !exists(search) {
        return Reply::error(format!("Search path not found: {search}"));
    }
    if files {
        let found = match rglob(&search_path, &pattern) {
            Ok(found) => found,
            Err(failure) => return error(failure.to_string()),
        };
        let mut matches: Vec<String> = found
            .iter()
            .filter(|path| is_file(path) && !owner_internal(path))
            .map(|path| relative(path, &search_path))
            .collect();
        matches.sort();
        let count = matches.len();
        matches.truncate(50);
        return Reply::done(vec![
            ("matches", Json::Array(matches.into_iter().map(Json::from).collect())),
            ("count", Json::from(count)),
        ]);
    }
    let regex = match SearchPattern::new(&pattern) {
        Ok(regex) => regex,
        Err(failure) => return Reply::error(format!("Invalid regex pattern: {failure}")),
    };
    let single = is_file(&search_path);
    let candidates = if single {
        vec![search_path.clone()]
    } else {
        match rglob(&search_path, "*") {
            Ok(found) => found,
            Err(failure) => return error(failure.to_string()),
        }
    };
    let result_root = if single { PathBuf::from(root) } else { search_path.clone() };
    let mut results: Vec<Json> = Vec::new();
    let mut skipped = 0usize;
    for file in candidates {
        if !is_file(&file) || owner_internal(&file) {
            continue;
        }
        let size = std::fs::metadata(&file).map(|metadata| metadata.len()).unwrap_or(0);
        if size > sylvia_domain::package_archive::PACKAGE_MEMBER_BYTE_LIMIT {
            if single {
                return Reply::coded(
                    "file_oversized",
                    "The selected file exceeds the supported package file size.",
                );
            }
            skipped += 1;
            continue;
        }
        let Ok(data) = std::fs::read(&file) else { continue };
        let Ok(text) = String::from_utf8(data) else { continue };
        for (index, line) in splitlines(&text).into_iter().enumerate() {
            if regex.search(line) {
                let length = line.chars().count();
                let content: String = line.chars().take(200).collect();
                results.push(map(vec![
                    ("file", Json::from(relative(&file, &result_root))),
                    ("line", Json::from(index + 1)),
                    ("content", Json::from(content)),
                    ("content_complete", Json::Bool(length <= 200)),
                ]));
                if results.len() >= 100 {
                    break;
                }
            }
        }
        if results.len() >= 100 {
            break;
        }
    }
    let count = results.len();
    Reply::done(vec![
        ("matches", Json::Array(results)),
        ("count", Json::from(count)),
        ("skipped_oversized_files", Json::from(skipped)),
    ])
}

fn get<'a>(params: &'a JsonMap, key: &str, default: &'a Json) -> &'a Json {
    params.get(key).unwrap_or(default)
}

/// A serializable question awaiting the player's answer.
fn ask_question(params: &JsonMap) -> Result<Json, String> {
    let (select, empty, empty_list) = (Json::from("select"), Json::from(""), Json::Array(Vec::new()));
    let kind = get(params, "type", &select).clone();
    let id = get(params, "id", &empty).clone();
    let awaiting = |kind: Json, data: Json| {
        Json::from(Reply::done(vec![
            ("status", Json::from("awaiting_answer")),
            ("widget", map(vec![("type", kind), ("data", data)])),
        ]))
    };
    if kind == "cascade" {
        let question = get(params, "question", &empty).clone();
        let options = get(params, "options", &empty_list).clone();
        let label = get(params, "action_label", &Json::from("Choose")).clone();
        let style = get(params, "action_style", &Json::from("primary")).clone();
        if !is_set(&question) {
            return Ok(Json::from(Reply::error("question is required for cascade widget type")));
        }
        let options = if is_set(&options) { options } else { Json::Array(Vec::new()) };
        let data = map(vec![
            ("question", question),
            ("id", id),
            ("options", options),
            ("action_label", label),
            ("action_style", style),
        ]);
        return Ok(awaiting(Json::from("cascade"), data));
    }
    for (name, summary) in
        [("complete", "Your campaign is ready!"), ("plan_complete", "Campaign plan written!")]
    {
        if kind == name {
            let data = map(vec![
                ("summary", get(params, "summary", &Json::from(summary)).clone()),
                ("campaign_id", get(params, "campaign_id", &empty).clone()),
                ("id", id),
            ]);
            return Ok(awaiting(Json::from(name), data));
        }
    }
    let question = get(params, "question", &empty).clone();
    if !is_set(&question) {
        return Ok(Json::from(Reply::error("question is required for select/text/confirm widget types")));
    }
    let mut data = vec![("question", question), ("id", id)];
    if kind == "select" || kind == "confirm" {
        let options = get(params, "options", &empty_list).clone();
        if !is_set(&options) {
            let name = kind.as_str().unwrap_or_default();
            return Ok(Json::from(Reply::error(format!(
                "options list is required for '{name}' widget type"
            ))));
        }
        data.push(("options", options));
    }
    Ok(awaiting(kind, map(data)))
}

/// A file tool: arguments that fit neither its schema nor `T` are refused with `code`; the path
/// they name must pass the guardrail.
fn file_tool<T: FileArguments>(
    workspace: &Arc<Workspace>,
    definition: &Json,
    code: &'static str,
    run: fn(T, &str, &str) -> Reply,
) -> CodedResult<ToolSpec> {
    let workspace = Arc::clone(workspace);
    ToolSpec::typed(definition, &[ToolsetName::BUILDER_TOOLS], code, move |arguments: T| {
        let file = match workspace.resolve(arguments.path(), T::WRITES) {
            Ok(file) => file,
            Err(denied) => return Ok(Json::from(Reply::error(denied))),
        };
        Ok(workspace.project(Json::from(run(arguments, &file, workspace.root()))))
    })
}

fn unknown_tool(name: &str) -> CodedError {
    CodedError::rejected(format!("'{name}'")).with_error_type("KeyError")
}

/// The constructor's Builder tools: `BUILDER_TOOL_DEFINITIONS` (and the public web search when
/// allowed), then `INTERVIEW_TOOL_DEFINITIONS`, in that order.
pub fn builder_workspace_tools(
    workspace: &Arc<Workspace>,
    allow_public_web: bool,
) -> CodedResult<Vec<ToolSpec>> {
    let mut definitions: Vec<&Json> = builder_tool_definitions().iter().collect();
    if allow_public_web {
        definitions.push(public_web_tool_definition());
    }
    let mut specs = Vec::new();
    for definition in definitions {
        specs.push(match definition["function"]["name"].as_str().unwrap_or_default() {
            "read_file" => file_tool(workspace, definition, "invalid_arguments", read_file)?,
            "write_file" => file_tool(workspace, definition, "invalid_arguments", write_file)?,
            "edit_file" => file_tool(workspace, definition, "invalid_edit", edit_file)?,
            "search_files" => file_tool(workspace, definition, "invalid_arguments", search_files)?,
            "delete_file" => file_tool(workspace, definition, "invalid_arguments", delete_file)?,
            "web_search" => {
                use super::web_search::{tool_web_search_at, Tokenizer, SEARCH_ENDPOINT};
                let workspace = Arc::clone(workspace);
                let handler: ToolHandler = Arc::new(move |params: &JsonMap| {
                    let result = tool_web_search_at(params, SEARCH_ENDPOINT, Tokenizer::shipped())?;
                    Ok(workspace.project(result))
                });
                ToolSpec::from_openai_schema(definition, handler, &[ToolsetName::BUILDER_TOOLS])?
            }
            other => return Err(unknown_tool(other)),
        });
    }
    for definition in interview_tool_definitions() {
        let handler: ToolHandler = match definition["function"]["name"].as_str().unwrap_or_default() {
            "ask_question" => Arc::new(ask_question),
            other => return Err(unknown_tool(other)),
        };
        specs.push(ToolSpec::from_openai_schema(definition, handler, &[ToolsetName::INTERVIEW_TOOLS])?);
    }
    Ok(specs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_args::assert_agrees;

    #[test]
    fn the_file_tools_agree_with_their_schemas() {
        let definition = |name: &str| {
            builder_tool_definitions()
                .iter()
                .find(|definition| definition["function"]["name"] == name)
                .expect("a Builder tool")
        };
        assert_agrees::<ReadFile>(definition("read_file"));
        assert_agrees::<WriteFile>(definition("write_file"));
        assert_agrees::<EditFile>(definition("edit_file"));
        assert_agrees::<SearchFiles>(definition("search_files"));
        assert_agrees::<DeleteFile>(definition("delete_file"));
    }
}
