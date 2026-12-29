//! `cargo xtask whole-reads`: who loads a whole campaign or a whole chat.
//!
//! A campaign's history and its chats grow for as long as it is played, so a player who waits for
//! one of them to load waits longer every evening. Everyday work reads the campaign as it stands
//! (`campaign_now`, `campaign_head`), a chat's own record (`session_record`), or what is new since a
//! known point (`campaign_events_after`, `session_messages_after`).
//!
//! Each place that still loads everything is in `xtask/whole-reads.txt`: its file, its function, the
//! read, how often, and under a heading that says why. A place that isn't listed fails, and so
//! does a line that matches no place, so the list only shrinks.
//!
//! It reads source text by the reads' names. Test code is left out, and so are the crates that can't
//! reach the store. What a listed function passes on is not followed: `tests/steady_reads.rs`
//! counts what the player's commands really read.

use crate::cycles::source_without_tests;
use regex::Regex;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const LIST: &str = "xtask/whole-reads.txt";

/// The reads that load everything, whatever calls them.
const READS: [&str; 5] =
    ["snapshot", "session_context", "raw_context", "campaign_session_contexts", "canonical_replay"];

/// Crates without the store. What they call `snapshot` is another thing, or a command they pass on.
const WITHOUT_THE_STORE: [&str; 3] = ["crates/sylvia-engine/", "crates/sylvia-provider/", "src-tauri/"];

/// A file, a function in it and a read.
type Place = (String, String, String);

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if !arguments.is_empty() {
        eprintln!("usage: cargo xtask whole-reads");
        return 2;
    }
    let result = source_without_tests(root).and_then(|sources| {
        let list =
            fs::read_to_string(root.join(LIST)).map_err(|error| format!("cannot read {LIST}: {error}"))?;
        Ok(problems(&places(&sources), &listed(&list)?))
    });
    match result {
        Err(message) => {
            eprintln!("whole-reads: {message}");
            1
        }
        Ok(problems) if problems.is_empty() => {
            println!("PASS: every load of a whole campaign or chat is in {LIST}");
            0
        }
        Ok(problems) => {
            for problem in problems {
                println!("{problem}");
            }
            println!(
                "FAIL: read the campaign as it stands, the chat's own record, or what is new since a known point; \
                 {LIST} holds the places that need everything, with why"
            );
            1
        }
    }
}

/// Every place in `sources` (path and text) that loads everything, with how often.
fn places(sources: &[(String, String)]) -> BTreeMap<Place, usize> {
    let names = READS.join("|");
    // A call with something to load, or the function handed on by its path.
    let load = Regex::new(&format!(r"(?:(?:\.|::)({names})\s*\(\s*[^)\s]|::({names})\s*[,)])"))
        .expect("a valid pattern");
    let function = Regex::new(r"\bfn\s+(\w+)").expect("a valid pattern");
    let mut found = BTreeMap::new();
    for (path, text) in sources {
        if WITHOUT_THE_STORE.iter().any(|name| path.starts_with(name)) {
            continue;
        }
        let functions: Vec<(usize, &str)> = function
            .captures_iter(text)
            .map(|named| (named.get(0).expect("the match").start(), named.get(1).expect("a name").as_str()))
            .collect();
        for call in load.captures_iter(text) {
            let at = call.get(0).expect("the match").start();
            let read = call.get(1).or_else(|| call.get(2)).expect("a name").as_str();
            let inside = functions.iter().take_while(|(start, _)| *start < at).last();
            let place = (path.clone(), inside.map_or("-", |(_, name)| *name).to_owned(), read.to_owned());
            *found.entry(place).or_default() += 1;
        }
    }
    found
}

/// The list's lines: `<file> <function> <read> <times>` under a `[why]` heading. `#` starts a comment.
fn listed(text: &str) -> Result<BTreeMap<Place, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut headed = false;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            headed = true;
            continue;
        }
        let wrong = |what: &str| format!("{LIST}:{}: {what}", index + 1);
        if !headed {
            return Err(wrong("a line before any [why]"));
        }
        let [file, function, read, times] = line.split_whitespace().collect::<Vec<_>>()[..] else {
            return Err(wrong("a line is `<file> <function> <read> <times>`"));
        };
        let times: usize = times.parse().map_err(|_| wrong("the last word is a number"))?;
        let place = (file.to_owned(), function.to_owned(), read.to_owned());
        if entries.insert(place, times).is_some() {
            return Err(wrong("this place is listed twice"));
        }
    }
    Ok(entries)
}

/// What the list doesn't say of the places, and what it says of none.
fn problems(places: &BTreeMap<Place, usize>, listed: &BTreeMap<Place, usize>) -> Vec<String> {
    let mut problems = Vec::new();
    for (place, times) in places {
        let (file, function, read) = place;
        let allowed = listed.get(place).copied().unwrap_or(0);
        if *times > allowed {
            problems.push(format!("{file}: {function} calls {read} {times} times; {allowed} are listed"));
        }
    }
    for (place, allowed) in listed {
        let (file, function, read) = place;
        let times = places.get(place).copied().unwrap_or(0);
        if times < *allowed {
            problems.push(format!(
                "{LIST}: {file} {function} {read} is listed {allowed} times and called {times}: lower or remove the line"
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(String, String, usize)> {
        places(&[("crates/sylvia-app/src/page.rs".to_owned(), text.to_owned())])
            .into_iter()
            .map(|((_, function, read), times)| (function, read, times))
            .collect()
    }

    #[test]
    fn a_load_is_found_in_its_function_however_it_is_called() {
        let text = "fn page() { store.snapshot(&id)?; let more = store.snapshot(\n        &id)?; }\n\
                    fn chat() { store.call(AuthorityStore::session_context) }\n\
                    fn other() { timing.snapshot(); let snapshot = 1; self.snapshot_of(1); }";
        assert_eq!(
            found(text),
            [("chat".into(), "session_context".into(), 1), ("page".into(), "snapshot".into(), 2)]
        );
    }

    #[test]
    fn the_list_only_shrinks() {
        let places = places(&[("a.rs".to_owned(), "fn page() { store.snapshot(&id) }".to_owned())]);
        let check = |list: &str| problems(&places, &listed(list).unwrap()).len();
        assert_eq!(check("[why]\na.rs page snapshot 1"), 0);
        assert_eq!(check("[why]"), 1, "a new place");
        assert_eq!(check("[why]\na.rs page snapshot 2"), 1, "one of two has gone");
        assert_eq!(check("[why]\na.rs page snapshot 1\na.rs gone snapshot 1"), 1, "a line for nothing");
        assert!(listed("a.rs page snapshot 1").is_err(), "a line without a reason");
        assert!(listed("[why]\na.rs page snapshot 1\na.rs page snapshot 1").is_err(), "twice");
    }
}
