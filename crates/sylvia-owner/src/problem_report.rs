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
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_base::Json;
use sylvia_domain::authority::PackageRole;
use sylvia_provider::config::presets::{preset, Preset};
use sylvia_provider::config::provider_settings::model_was_listed;

/// Where a player reports a problem. Nothing is filled in there.
pub const ISSUE_PAGE: &str = "https://github.com/pneuma-io/sylvia-gm/issues/new";

/// The most different errors a report lists, newest first.
const MOST_ERRORS: usize = 20;

/// The most letters of a model's name from a service the player runs.
const MODEL_NAME: usize = 80;

/// Services whose list may mix an account's own models in with everyone's, under names that don't
/// tell them apart.
const LISTS_AN_ACCOUNTS_OWN: [&str; 1] = ["together"];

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

    /// A version written as numbers and dots. Anything else could be a word someone chose.
    fn version(value: &str) -> Option<Self> {
        let numbers: Option<Vec<u32>> = value.split('.').map(|part| part.parse().ok()).collect();
        let numbers = numbers?.iter().map(u32::to_string).collect::<Vec<_>>();
        Some(Self(Cow::Owned(numbers.join("."))))
    }

    /// A model's name as its service listed it. A service the player runs may list a file, so only
    /// what follows the folders is shown, and only the signs a model's name is made of.
    ///
    /// `None` for a model made for one account: its name holds that account's.
    fn listed_model(preset: &Preset, name: &str) -> Option<Self> {
        let sign = |sign: &char| sign.is_ascii_alphanumeric() || matches!(sign, '.' | '_' | '-' | ':');
        let account = name.strip_prefix("accounts/").and_then(|rest| rest.split('/').next());
        let made_for_an_account = name.starts_with("ft:")
            || account.is_some_and(|account| account != preset.id)
            || LISTS_AN_ACCOUNTS_OWN.contains(&preset.id);
        if made_for_an_account {
            return None;
        }
        if !preset.endpoint_editable {
            let plain = name.chars().all(|part| sign(&part) || part == '/');
            return plain.then(|| Self(Cow::Owned(name.to_owned())));
        }
        let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let shown: String = last.chars().filter(sign).take(MODEL_NAME).collect();
        (!shown.is_empty()).then_some(Self(Cow::Owned(shown)))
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
        Line { heading: "Service", said: vec![service] },
        Line { heading: "Model", said: vec![model] },
    ];
    ProblemReport { about, faults: faults(&diagnostics.faults(), open.message) }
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
            return out;
        }
        out.push_str("\nRecent errors, newest first\n");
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
        out
    }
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
async fn model(context: &DispatchContext, session_id: Option<&str>) -> (Shown, Shown) {
    let unread = || (Shown::from(COULD_NOT_READ), Shown::from(COULD_NOT_READ));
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
    let Some(chosen) = open.or_else(default) else { return ("none chosen".into(), "none chosen".into()) };
    let saved = settings["configured"].as_array().into_iter().flatten().find_map(|service| {
        let models = service["models"].as_array()?;
        let model = models.iter().find(|model| model["canonical_id"].as_str() == Some(&chosen))?;
        Some((service["provider_id"].as_str()?, service["preset_id"].as_str()?, model["id"].as_str()?))
    });
    let Some((provider_id, preset_id, model_id)) = saved else {
        return ("no longer set up".into(), "no longer set up".into());
    };
    let preset = preset(preset_id);
    let service = match preset {
        Some(preset) if preset.id != "custom" => preset.name.into(),
        _ => "a custom service".into(),
    };
    let shipped = sylvia_provider::model_facts::shipped_model_id(model_id).map(Shown::from);
    let listed = || {
        let path = config_path(context);
        let listed = with_sources(|sources| model_was_listed(sources, &path, provider_id, model_id));
        preset.filter(|_| listed.unwrap_or(false)).and_then(|preset| Shown::listed_model(preset, model_id))
    };
    (service, shipped.or_else(listed).unwrap_or_else(|| "a model you added".into()))
}

/// The log's errors as the report shows them, newest first, and the one the player opened it from.
fn faults(kept: &[KeptFault], message: Option<&str>) -> Vec<Fault> {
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
            let mut lines = vec![
                Line { heading: "While", said: words([kept.event, kept.operation]) },
                Line { heading: "Error", said: words([kept.error_code, kept.error_type]) },
            ];
            if kept.failed {
                lines.extend(message_lines(kept.said));
            }
            let seen = Some((Shown::time(kept.last_seen), Shown::number(kept.count)));
            Fault { seen, opened_from, lines }
        })
        .collect();
    if opened.is_some() && !found {
        faults.insert(0, Fault { seen: None, opened_from: true, lines: message_lines(opened_said) });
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

    #[test]
    fn a_listed_model_shows_no_folder_and_no_account() {
        let shown = |service: &str, name: &str| {
            Shown::listed_model(preset(service).unwrap(), name).map(|shown| shown.to_string())
        };
        let own = "C:\\Users\\Mira Vale\\models\\hollyhock 7b.Q4_K_M.gguf";
        for service in ["custom", "lm_studio", "ollama"] {
            assert_eq!(shown(service, own).as_deref(), Some("hollyhock7b.Q4_K_M.gguf"));
            assert_eq!(shown(service, "/home/mira/hollyhock:7b").as_deref(), Some("hollyhock:7b"));
            assert_eq!(shown(service, "/home/mira/"), None);
        }
        assert_eq!(shown("custom", &"a".repeat(200)), Some("a".repeat(80)));
        assert_eq!(shown("openrouter", "maker/model-1:free").as_deref(), Some("maker/model-1:free"));
        assert_eq!(shown("openrouter", "maker/a model"), None);
        assert_eq!(
            shown("fireworks", "accounts/fireworks/models/m").as_deref(),
            Some("accounts/fireworks/models/m")
        );
        for (service, name) in [
            ("openai", "ft:model-1:mira-vale:hollyhock:1a"),
            ("fireworks", "accounts/mira-vale/models/hollyhock"),
            ("together", "mira-vale/hollyhock"),
        ] {
            assert_eq!(shown(service, name), None, "{name}");
        }
    }

    #[test]
    fn only_a_version_of_numbers_is_shown() {
        assert_eq!(Shown::version("0.3.42").map(|shown| shown.to_string()), Some("0.3.42".into()));
        for words in ["1.0.0-mira-vale", "Mira", "", "1..2"] {
            assert_eq!(Shown::version(words), None, "{words}");
        }
    }
}
