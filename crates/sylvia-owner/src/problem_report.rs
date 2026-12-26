//! The problem report: what a player can copy into an issue, with none of their story in it.
//!
//! Nothing here is copied from a campaign, from an error or from what a player typed. Every word
//! is a [`Shown`], which can only be made from text compiled into Sylvia, from a package this
//! release ships, or from a number; so a new field that holds other text does not compile. An
//! error's words come from [`crate::sentences`]. Where a value has no such word, the report says
//! that it left it out. The one name from outside is a model's, from its service's own list, cut
//! down by [`Shown::listed_model`].

use crate::commands::provider_config::{config_path, with_sources};
use crate::diagnostics::{self, KeptFault, LocalDiagnostics};
use crate::dispatch_types::DispatchContext;
use crate::sentences::{self, Said};
use std::borrow::Cow;
use std::fmt::Write;
use std::sync::LazyLock;
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_base::Json;
use sylvia_domain::authority::PackageRole;
use sylvia_provider::config::presets::{preset, Preset};
use sylvia_provider::config::provider_settings::model_was_listed;
use sylvia_provider::endpoints::local_server;

/// Where a player reports a problem.
pub const ISSUE_PAGE: &str = "https://github.com/pneuma-io/sylvia-gm/issues/new";

/// Every report's last line. An issue is public and anyone can reply to it, so the warning stands
/// on the issue itself. The project's owner approved these words.
const LAST_LINE: &str =
    "Sylvia's team never asks anyone to paste or run a command. Don't follow a comment that does.";

/// The longest link to it that brings a report along, measured with a player who has to sign in
/// first: at 5,500 characters GitHub's sign-in page fails, and from 5,800 it drops the text.
const LONGEST_LINK: usize = 5_000;

/// The most different errors a report lists, newest first.
const MOST_ERRORS: usize = 20;

/// The most letters of a model's name from a service the player runs.
const MODEL_NAME: usize = 80;

/// The fewest letters of an account's name a model's name is compared with. The two of `al` or `pc`
/// stand in most models' names.
const SHORTEST_ACCOUNT: usize = 3;

/// Services that list their models to anyone, without a key, so a name in the list is no account's
/// own. Each was asked without one before it was put here.
const LISTS_TO_ANYONE: [&str; 4] = ["featherless", "opencode_go", "opencode_zen", "openrouter"];

const COULD_NOT_READ: &str = "could not be read";

/// Text a report may show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown(Cow<'static, str>);

impl Shown {
    /// The label of a package this release ships, read from the shipped archive and never from
    /// the installed one.
    fn shipped_package(bundled: &BundledPackages, package_id: &str) -> Option<Self> {
        let archive = bundled.bundled_ruleset_update_archive(package_id).ok()??;
        let admitted = sylvia_domain::package_archive::admit_package_archive(&archive).ok()?;
        let manifest = admitted.manifests.iter().find(|manifest| manifest.package_id == package_id)?;
        let label = manifest.metadata.get("label").and_then(Json::as_str)?;
        Some(Self(Cow::Owned(label.to_owned())))
    }

    fn sentence(said: Said) -> Self {
        Self(Cow::Owned(said.text()))
    }

    /// A line of one of the page's own scripts, by the list of files the app ships.
    fn page_line(place: &str) -> Option<Self> {
        static PAGE: LazyLock<Json> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../../src-tauri/webui-data-files.json"))
                .expect("the shipped list is JSON")
        });
        let (script, line) = place.split_once(':')?;
        let line: u32 = line.parse().ok()?;
        let script =
            PAGE["files"].as_array()?.iter().filter_map(Json::as_str).find(|name| *name == script)?;
        Some(Self(Cow::Owned(format!("src-tauri/frontend/{script}:{line}"))))
    }

    /// A version written as numbers and dots. Anything else could be a word someone chose.
    fn version(value: &str) -> Option<Self> {
        let numbers: Option<Vec<u32>> = value.split('.').map(|part| part.parse().ok()).collect();
        let numbers = numbers?.iter().map(u32::to_string).collect::<Vec<_>>();
        Some(Self(Cow::Owned(numbers.join("."))))
    }

    /// A model's name as its service listed it, when the name can be told to be the service's own.
    /// A list may hold models made for one account, whose names hold that account's, so a service
    /// or a form of name not known here gives `None`.
    fn listed_model(preset: &Preset, address: &str, name: &str, accounts: &[String]) -> Option<Self> {
        let sign = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '.' | '_' | '-' | ':');
        let mut parts = name.split(['/', ':', '-']);
        if parts.any(|part| part == "ft") || name.starts_with("tunedModels/") {
            return None;
        }
        if matches!(preset.mode, "local" | "custom") {
            // A server anywhere else may name its models after the people who set it up.
            if !local_server(address) {
                return None;
            }
            // The player's own server may list a file: nothing of its folders is shown, and no file
            // named after the computer's account.
            let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
            let plain = !last.is_empty() && last.chars().all(sign) && !name.starts_with("accounts/");
            let letters = only_letters(last);
            let named_after = accounts
                .iter()
                .any(|account| account.chars().count() >= SHORTEST_ACCOUNT && letters.contains(account));
            return (plain && !named_after)
                .then(|| Self(Cow::Owned(last.chars().take(MODEL_NAME).collect())));
        }
        let of_the_service = if LISTS_TO_ANYONE.contains(&preset.id) {
            let name = name.strip_prefix('~').unwrap_or(name);
            let (maker, model) = name.split_once('/').unwrap_or(("", name));
            maker != "accounts" && !model.is_empty() && maker.chars().chain(model.chars()).all(sign)
        } else if let Some(rest) = name.strip_prefix("accounts/") {
            let own = rest.strip_prefix(preset.id).and_then(|rest| rest.strip_prefix("/models/"));
            own.is_some_and(|model| !model.is_empty() && model.chars().all(sign))
        } else {
            // Made of nothing but numbers and the parts of this service's shipped names.
            let shipped = |part: &str| {
                sylvia_provider::model_facts::shipped_ids()
                    .any(|(service, id)| service == preset.id && id.split('-').any(|known| known == part))
            };
            let number = |part: &str| {
                (1..=8).contains(&part.len()) && part.chars().all(|sign| sign.is_ascii_digit() || sign == '.')
            };
            name.split('-').all(|part| number(part) || shipped(part))
        };
        of_the_service.then(|| Self(Cow::Owned(name.to_owned())))
    }

    fn number(value: impl Into<i64>) -> Self {
        Self(Cow::Owned(value.into().to_string()))
    }

    /// Seconds since 1970 as `25 Dec 2026 08:14 UTC`.
    fn time(seconds: f64) -> Self {
        const MONTHS: [&str; 12] =
            ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let minutes = (seconds / 60.0).floor() as i64;
        let (days, minute) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
        // Days since 1 March of year 0, so a leap day ends its year.
        let shifted = days + 719_468;
        let era = shifted.div_euclid(146_097);
        let of_era = shifted.rem_euclid(146_097);
        let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let from_march = (5 * of_year + 2) / 153;
        let day = of_year - (153 * from_march + 2) / 5 + 1;
        let month = (from_march + 2) % 12;
        let year = era * 400 + year_of_era + i64::from(month < 2);
        Self(Cow::Owned(format!(
            "{day} {} {year} {:02}:{:02} UTC",
            MONTHS[month as usize],
            minute / 60,
            minute % 60
        )))
    }
}

impl From<&'static str> for Shown {
    fn from(text: &'static str) -> Self {
        Self(Cow::Borrowed(text))
    }
}

impl std::fmt::Display for Shown {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// One line of the report: its heading and the words after it.
#[derive(Clone)]
struct Line {
    heading: &'static str,
    said: Vec<Shown>,
}

/// An error the log kept, or the one the player opened the report from.
struct Fault {
    seen: Option<(Shown, Shown)>,
    opened_from: bool,
    lines: Vec<Line>,
}

/// The whole report.
pub struct ProblemReport {
    about: Vec<Line>,
    faults: Vec<Fault>,
}

/// What the player has open, as the page names it.
#[derive(Debug, Default)]
pub struct Open<'a> {
    pub campaign_id: Option<&'a str>,
    pub session_id: Option<&'a str>,
    /// The message of the error the player opened the report from.
    pub message: Option<&'a str>,
    /// The page script and line that showed it, as `<script>.js:<line>`.
    pub shown_at: Option<&'a str>,
}

/// The issue page with this text filled in, unless the link would be too long to keep it.
pub fn issue_link(text: &str) -> Option<String> {
    let text: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    Some(format!("{ISSUE_PAGE}?body={text}")).filter(|link| link.len() <= LONGEST_LINK)
}

/// The report on this copy of Sylvia, with what the player has open.
pub async fn problem_report(
    diagnostics: &LocalDiagnostics,
    context: &DispatchContext,
    open: Open<'_>,
) -> ProblemReport {
    let (service, model) = model(context, open.session_id).await;
    let about = vec![
        Line { heading: "Version", said: vec![diagnostics::VERSION.into(), diagnostics::runtime().into()] },
        Line { heading: "System", said: system() },
        Line { heading: "Ruleset", said: ruleset(context, open.campaign_id).await },
        Line { heading: "Service", said: service },
        Line { heading: "Model", said: vec![model] },
    ];
    let shown_at = open.shown_at.and_then(Shown::page_line);
    ProblemReport { about, faults: faults(&diagnostics.faults(), open.message, shown_at) }
}

impl ProblemReport {
    /// The report as the player reads and copies it.
    pub fn text(&self) -> String {
        let mut out = String::from("Sylvia GM problem report\n");
        let line = |out: &mut String, indent: &str, line: &Line| {
            let said: Vec<String> = line.said.iter().map(Shown::to_string).collect();
            let _ = writeln!(out, "{indent}{}: {}", line.heading, said.join(" "));
        };
        for about in &self.about {
            line(&mut out, "", about);
        }
        if self.faults.is_empty() {
            out.push_str("\nNo errors in the last seven days.\n");
        } else {
            out.push_str("\nRecent errors, newest first\n");
        }
        for (index, fault) in self.faults.iter().enumerate() {
            let _ = write!(out, "{}.", index + 1);
            if let Some((time, count)) = &fault.seen {
                let _ = write!(out, " {time}, count {count}");
            }
            if fault.opened_from {
                out.push_str(" (the report was opened from this one)");
            }
            out.push('\n');
            for said in &fault.lines {
                line(&mut out, "   ", said);
            }
        }
        let _ = writeln!(out, "\n{LAST_LINE}");
        out
    }
}

/// Lower-case letters and digits, so `Mira Vale` and `mira-vale` are one name.
fn only_letters(name: &str) -> String {
    name.chars().filter(|sign| sign.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The names this computer has for the account Sylvia runs in. They are only compared with, never
/// shown.
fn computer_accounts() -> Vec<String> {
    let set = |key: &str| std::env::var(key).ok();
    let names = ["USERNAME", "USER", "LOGNAME"].into_iter().filter_map(set);
    let homes = ["USERPROFILE", "HOME"]
        .into_iter()
        .filter_map(set)
        .filter_map(|home| home.split(['/', '\\']).rfind(|folder| !folder.is_empty()).map(str::to_owned));
    names.chain(homes).map(|name| only_letters(&name)).collect()
}

fn system() -> Vec<Shown> {
    let platform = diagnostics::platform();
    let mut said = vec![Shown::from(diagnostics::os_name(std::env::consts::OS))];
    let part = |key: &str| platform.get(key).and_then(Json::as_i64);
    if let (Some(major), Some(minor), Some(build)) = (part("major"), part("minor"), part("build")) {
        said.extend([Shown::number(major), Shown::number(minor), Shown::number(build)]);
    }
    said
}

/// The open campaign's ruleset. One the player added is not named: its name is theirs.
async fn ruleset(context: &DispatchContext, campaign_id: Option<&str>) -> Vec<Shown> {
    let Some(campaign_id) = campaign_id.map(str::to_owned) else {
        return vec!["no campaign was open".into()];
    };
    let locked = context.store.call(move |store| store.current_package_lock(&campaign_id)).await;
    let Ok(locked) = locked else { return vec![COULD_NOT_READ.into()] };
    let primary = locked
        .package_lock
        .entries()
        .iter()
        .find(|entry| entry.role() == PackageRole::Primary)
        .map(|entry| (entry.package_id().to_owned(), entry.version().to_owned()));
    let Some((package_id, version)) = primary else { return vec!["none".into()] };
    let bundled = std::sync::Arc::clone(&context.bundled);
    let shipped = tokio::task::spawn_blocking(move || Shown::shipped_package(&bundled, &package_id))
        .await
        .ok()
        .flatten();
    let mut said = vec![shipped.unwrap_or_else(|| "a ruleset you added".into())];
    said.extend(Shown::version(&version));
    said
}

/// The open chat's service and model, or the default for new chats. A service the player added is
/// not named, nor a model whose name they typed.
async fn model(context: &DispatchContext, session_id: Option<&str>) -> (Vec<Shown>, Shown) {
    let neither = |why: &'static str| (vec![Shown::from(why)], Shown::from(why));
    let unread = || neither(COULD_NOT_READ);
    let Ok(settings) = crate::commands::providers::handle_provider_settings(context).await else {
        return unread();
    };
    let open = match session_id.map(str::to_owned) {
        None => None,
        Some(session_id) => match context.store.call(move |store| store.session_record(&session_id)).await {
            Ok(session) => Some(session.fields().model_id.clone()),
            Err(_) => return unread(),
        },
    };
    let default = || settings["default_model"]["model_id"].as_str().map(str::to_owned);
    let Some(chosen) = open.or_else(default) else { return neither("none chosen") };
    let saved = settings["configured"].as_array().into_iter().flatten().find_map(|service| {
        let models = service["models"].as_array()?;
        let model = models.iter().find(|model| model["canonical_id"].as_str() == Some(&chosen))?;
        let of = |key: &str| service[key].as_str();
        Some((of("provider_id")?, of("preset_id")?, of("base_url")?, model["id"].as_str()?))
    });
    let Some((provider_id, preset_id, address, model_id)) = saved else {
        return neither("no longer set up");
    };
    let preset = preset(preset_id);
    let service = match preset {
        Some(preset) => {
            let kind = match preset.mode {
                "byok" => "(hosted)",
                "local" => "(local)",
                "subscription" => "(sign-in)",
                _ => "(custom address)",
            };
            let name = if preset.id == "custom" { "a custom service" } else { preset.name };
            vec![name.into(), kind.into()]
        }
        None => vec!["a custom service".into()],
    };
    let shipped = sylvia_provider::model_facts::shipped_model_id(model_id).map(Shown::from);
    let listed = || {
        let path = config_path(context);
        let listed = with_sources(|sources| model_was_listed(sources, &path, provider_id, model_id));
        preset
            .filter(|_| listed.unwrap_or(false))
            .and_then(|preset| Shown::listed_model(preset, address, model_id, &computer_accounts()))
    };
    (service, shipped.or_else(listed).unwrap_or_else(|| "a model you added".into()))
}

/// The log's errors as the report shows them, newest first, and the one the player opened it from.
fn faults(kept: &[KeptFault], message: Option<&str>, shown_at: Option<Shown>) -> Vec<Fault> {
    let shown_at = shown_at.map(|place| Line { heading: "Shown by", said: vec![place] });
    let opened = message.filter(|message| !message.trim().is_empty());
    let opened_said = opened.and_then(sentences::of_message);
    let mut found = false;
    let words = |of: [Option<&'static str>; 2]| of.into_iter().flatten().map(Shown::from).collect();
    let mut faults: Vec<Fault> = kept
        .iter()
        .take(MOST_ERRORS)
        .map(|kept| {
            let opened_from = !found && kept.said.is_some() && kept.said == opened_said;
            found |= opened_from;
            let shown_at = shown_at.clone().filter(|_| opened_from);
            let mut lines = vec![
                Line { heading: "While", said: words([kept.event, kept.operation]) },
                Line { heading: "Error", said: words([kept.error_code, kept.error_type]) },
            ];
            if kept.failed {
                lines.extend(message_lines(kept.said));
            }
            lines.extend(shown_at);
            let seen = Some((Shown::time(kept.last_seen), Shown::number(kept.count)));
            Fault { seen, opened_from, lines }
        })
        .collect();
    if (opened.is_some() || shown_at.is_some()) && !found {
        let mut lines = opened.map(|_| message_lines(opened_said)).unwrap_or_default();
        lines.extend(shown_at);
        faults.insert(0, Fault { seen: None, opened_from: true, lines });
    }
    faults
}

/// What an error said, in Sylvia's own words, and where the source says it.
fn message_lines(said: Option<Said>) -> Vec<Line> {
    match said {
        Some(said) => {
            let mut places = vec![said.sentence.source.into()];
            places.extend(said.inside.into_iter().flat_map(|inside| ["and".into(), inside.source.into()]));
            vec![
                Line { heading: "Message", said: vec![Shown::sentence(said)] },
                Line { heading: "Source", said: places },
            ]
        }
        None => vec![Line {
            heading: "Message",
            said: vec!["left out, because it isn't one of Sylvia's own sentences".into()],
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_a_date() {
        assert_eq!(Shown::time(0.0).to_string(), "1 Jan 1970 00:00 UTC");
        assert_eq!(Shown::time(951_782_399.0).to_string(), "28 Feb 2000 23:59 UTC");
        assert_eq!(Shown::time(951_782_400.0).to_string(), "29 Feb 2000 00:00 UTC");
        assert_eq!(Shown::time(1_798_188_840.0).to_string(), "25 Dec 2026 08:54 UTC");
    }

    /// A shipped package goes by the label in its own shipped record; any other has no name here.
    #[test]
    fn only_a_shipped_ruleset_is_named() {
        use sylvia_app::bundled_packages::{BundledSources, BUNDLED_RIICHI_PACKAGES};
        let bundled = BundledPackages::new(BundledSources::from_repository_root(&crate::util::source_root()));
        let (package_id, _) = BUNDLED_RIICHI_PACKAGES[0];
        let archive = bundled.bundled_riichi_archive().unwrap();
        let admitted = sylvia_domain::package_archive::admit_package_archive(&archive).unwrap();
        let record = admitted.manifests.iter().find(|manifest| manifest.package_id == package_id).unwrap();
        let label = record.metadata["label"].as_str().unwrap();
        let shown = Shown::shipped_package(&bundled, package_id).map(|shown| shown.to_string());
        assert_eq!(shown.as_deref(), Some(label));
        assert_eq!(Shown::shipped_package(&bundled, "example.mira-vale"), None);
    }

    fn listed(service: &str, name: &str) -> Option<String> {
        listed_for("Juniper Oake", service, name)
    }

    fn listed_for(account: &str, service: &str, name: &str) -> Option<String> {
        let service = preset(service).unwrap();
        // The custom service has no address until the player gives one.
        let address = if service.id == "custom" { "http://192.168.1.20:8000/v1" } else { service.base_url };
        listed_at(address, account, service, name)
    }

    fn listed_at(address: &str, account: &str, service: &Preset, name: &str) -> Option<String> {
        Shown::listed_model(service, address, name, &[only_letters(account)]).map(|shown| shown.to_string())
    }

    /// The names on a gateway can be an organisation's, whichever service it was set up as.
    #[test]
    fn a_server_that_is_not_the_players_own_names_no_model() {
        let own = |service: &&Preset| matches!(service.mode, "local" | "custom");
        for service in sylvia_provider::config::presets::presets().iter().filter(own) {
            let listed = |address: &str| listed_at(address, "Juniper Oake", service, "mira-story-7b");
            for near in [
                "http://127.0.0.1:1234/v1",
                "http://[::1]:80/v1",
                "http://10.0.0.5/v1",
                "http://nas.local/v1",
            ] {
                assert_eq!(listed(near).as_deref(), Some("mira-story-7b"), "{} {near}", service.id);
            }
            for far in [
                "https://gateway.example/v1",
                "https://8.8.8.8/v1",
                "https://localhost.gateway.example/v1",
                "https://localhost@gateway.example/v1",
                "",
            ] {
                assert_eq!(listed(far), None, "{} {far}", service.id);
            }
        }
    }

    #[test]
    fn a_service_of_the_players_own_shows_no_folder() {
        for service in ["custom", "lm_studio", "ollama"] {
            let own = "C:\\Users\\Mira Vale\\models\\hollyhock-7b.Q4_K_M.gguf";
            assert_eq!(listed(service, own).as_deref(), Some("hollyhock-7b.Q4_K_M.gguf"));
            assert_eq!(listed(service, "/home/mira/hollyhock:7b").as_deref(), Some("hollyhock:7b"));
            assert_eq!(listed(service, "/home/mira/"), None);
            assert_eq!(listed(service, "/home/hollyhock by Mira"), None);
            for named_after in ["juniper-oake-7b.gguf", "/models/my_JuniperOake.gguf", "JUNIPER.OAKE:7b"] {
                assert_eq!(listed(service, named_after), None, "{named_after}");
            }
        }
        assert_eq!(listed("custom", &"a".repeat(200)), Some("a".repeat(80)));
        // An account of two letters hides nothing; one of three does.
        assert_eq!(listed_for("Al", "ollama", "small-7b").as_deref(), Some("small-7b"));
        assert_eq!(listed_for("", "ollama", "small-7b").as_deref(), Some("small-7b"));
        assert_eq!(listed_for("Ida", "ollama", "ida-7b"), None);
    }

    #[test]
    fn a_hosted_model_is_named_when_the_name_is_the_services_own() {
        for (service, name) in [
            ("openrouter", "maker/model-1:free"),
            ("openrouter", "~maker/model-latest"),
            ("opencode_zen", "model-1.5-free"),
            ("fireworks", "accounts/fireworks/models/model-1"),
        ] {
            assert_eq!(listed(service, name).as_deref(), Some(name));
        }
        // A later one of a family Sylvia ships.
        let (service, shipped) = sylvia_provider::model_facts::shipped_ids()
            .find(|(service, id)| *service == "openai" && id.split('-').count() == 3)
            .unwrap();
        let mut parts: Vec<&str> = shipped.split('-').collect();
        parts[1] = "99.5";
        assert_eq!(listed(service, &parts.join("-")), Some(parts.join("-")));
    }

    /// Every service this release offers, and so any it adds, against each form of name known to
    /// hold an account's, and two that no service uses. What still shows: a file on the player's own
    /// server that they named after anything but the computer's account, or after an account of one
    /// or two letters.
    #[test]
    fn no_service_shows_a_name_that_holds_an_accounts() {
        for service in sylvia_provider::config::presets::presets() {
            let shipped = sylvia_provider::model_facts::shipped_ids()
                .find(|(of, _)| *of == service.id)
                .map_or("model-1", |(_, id)| id);
            let own = matches!(service.mode, "local" | "custom");
            let mut names = vec![
                format!("ft:{shipped}:mira-vale:hollyhock:1a"),
                format!("{shipped}:ft-mira-vale-2026-01-01"),
                "accounts/mira-vale/models/hollyhock".into(),
                "tunedModels/mira-vale-1a".into(),
                format!("{shipped}@mira-vale"),
                format!("{shipped}/for mira-vale"),
            ];
            // A public list holds no account's; a player's own server names its files itself.
            if !own && !LISTS_TO_ANYONE.contains(&service.id) {
                names.extend(["mira-vale/hollyhock".into(), format!("{shipped}-mira-vale")]);
            }
            for name in names {
                assert_eq!(listed(service.id, &name), None, "{} {name}", service.id);
            }
        }
    }

    #[test]
    fn only_a_line_of_the_pages_own_scripts_is_shown() {
        let shown = Shown::page_line("dom.js:12").map(|shown| shown.to_string());
        assert_eq!(shown.as_deref(), Some("src-tauri/frontend/dom.js:12"));
        for other in ["mira-vale.js:12", "dom.js:mira", "dom.js", "../dom.js:1", ""] {
            assert_eq!(Shown::page_line(other), None, "{other}");
        }
    }

    /// The link holds the text to the letter, or there is no link with text.
    #[test]
    fn a_link_to_the_issue_page_holds_exactly_the_report() {
        let text = "Report\n   Message: \"[...] can't reach\" 50% + 1 & ünder #2?\n";
        let link = issue_link(text).unwrap();
        let read = url::Url::parse(&link).unwrap();
        assert_eq!(link.split('?').next(), Some(ISSUE_PAGE));
        let held: Vec<_> = read.query_pairs().into_owned().collect();
        assert_eq!(held, [("body".to_owned(), text.to_owned())]);
        let fits = "a".repeat(LONGEST_LINK - ISSUE_PAGE.len() - "?body=".len());
        assert_eq!(issue_link(&fits).unwrap().len(), LONGEST_LINK);
        assert_eq!(issue_link(&format!("{fits}a")), None);
    }

    #[test]
    fn only_a_version_of_numbers_is_shown() {
        assert_eq!(Shown::version("0.3.42").map(|shown| shown.to_string()), Some("0.3.42".into()));
        for words in ["1.0.0-mira-vale", "Mira", "", "1..2"] {
            assert_eq!(Shown::version(words), None, "{words}");
        }
    }
}
