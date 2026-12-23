//! The module's side of the page's worker. The worker writes a request file and reads a reply file
//! in the module's in-memory folder, so neither side handles the other's memory.
//!
//! `/lab` holds the fight: `fight.sqlite3`, `fight.json`, `rules.bin`, and `files/`, laid out as the
//! repository, for the files a command may read.

use crate::fight::Fight;
use crate::Lab;
use serde_json::json;
use std::cell::RefCell;
use std::path::Path;
use sylvia_base::Json;

thread_local! { static LAB: RefCell<Option<Lab>> = const { RefCell::new(None) }; }

/// `{"method", "params"}` in `/lab/request.json`, answered in `/lab/reply.json`. `open` and `rules`
/// start the fight; every other method is the page's.
#[expect(unsafe_code, reason = "an exported function has a fixed name")]
#[no_mangle]
pub extern "C" fn lab_call() {
    let reply =
        answer().unwrap_or_else(|message| json!({"ok": false, "error": {"code": "lab", "message": message}}));
    std::fs::write("/lab/reply.json", reply.to_string()).expect("the reply is written");
}

fn answer() -> Result<Json, String> {
    let read =
        |name: &str| std::fs::read(Path::new("/lab").join(name)).map_err(|error| format!("{name}: {error}"));
    let request: Json = serde_json::from_slice(&read("request.json")?).map_err(|error| error.to_string())?;
    let method = request["method"].as_str().unwrap_or_default();
    let params = &request["params"];
    LAB.with(|slot| {
        let mut slot = slot.borrow_mut();
        if method == "open" {
            let fight = Fight::read(&read("fight.json")?)?;
            let dice = params["dice"].as_i64().map(i128::from);
            *slot = Some(Lab::open(Path::new("/lab/fight.sqlite3"), fight, Path::new("/lab/files"), dice)?);
            return Ok(json!({"ok": true, "result": null}));
        }
        let lab = slot.as_mut().ok_or("the fight isn't open")?;
        if method == "rules" {
            lab.use_rules(&read("rules.bin")?)?;
            return Ok(json!({"ok": true, "result": null}));
        }
        Ok(lab.call(method, params))
    })
}
