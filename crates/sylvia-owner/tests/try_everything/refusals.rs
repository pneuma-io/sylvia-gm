//! A level answered from a refusal alone, as a Game Master that calls the level-up action with no
//! picks answers it: the lines say every open choice, what each allows and which answer opens it,
//! and nothing else is read here.

use crate::levels::on_sheet;
use serde_json::{json, Value as J};
use sylvia_app::character_building::{Character as Sheet, Rules, Stage};

/// The most characters a refusal may take of a model's context.
const LONGEST: usize = 16_000;

/// Why the refusal to an empty call doesn't let its reader finish the level in the next one, or
/// `None` when it does.
pub fn unanswerable(rules: &Rules, character: &Sheet, campaign: &J) -> Option<String> {
    let lines = rules.refusal(Stage::Advancement, character, &json!({}), campaign);
    let length: usize = lines.iter().map(|line| line.len() + 1).sum();
    if length > LONGEST {
        return Some(format!("The refusal to a level-up without picks is {length} characters long."));
    }
    let picks = answers(&lines, |id| on_sheet(character, id));
    let refused = rules.check(Stage::Advancement, character, &picks, campaign);
    let first = refused.iter().find(|finding| finding.refuses())?;
    Some(format!(
        "Answers taken from the refusal alone are refused: {} {}: {} (picks {picks})",
        first.code,
        first.choice.as_deref().unwrap_or("-"),
        first.reason
    ))
}

/// One line about a choice: which answers open it, its name, and what it allows.
struct Told<'a> {
    under: Vec<(&'a str, Vec<&'a str>)>,
    key: &'a str,
    how: &'a str,
    /// More options of the line before it.
    more: bool,
}

fn told(line: &str) -> Option<Told<'_>> {
    let (head, how) = line.split_once(": ")?;
    let (under, key) = match head.strip_prefix("If ") {
        None => (Vec::new(), head),
        Some(rest) => {
            let (conditions, key) = rest.split_once(", ")?;
            let under = conditions
                .split(" and ")
                .filter_map(|condition| condition.split_once(" is "))
                .map(|(choice, options)| (choice, options.split(" or ").collect()))
                .collect();
            (under, key)
        }
    };
    let (key, more) = key.strip_suffix(", more").map_or((key, false), |key| (key, true));
    let named = !key.is_empty() && !key.contains(' ') && !key.contains(',');
    named.then_some(Told { under, key, how, more })
}

/// The option ids in `list`, each with the most points it takes. One that needs another picked with
/// it is left out: the reader takes the plain ones.
fn options(list: &str) -> Vec<(&str, i64)> {
    let id = |text: &str| text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    list.trim_end_matches(['.', ','])
        .split(", ")
        .filter(|option| !option.rsplit(')').next().is_some_and(|after| after.contains(" with ")))
        .filter_map(|option| {
            let name = option.split(' ').next().filter(|name| !name.is_empty() && id(name))?;
            let most = option.rsplit_once(" at most ").and_then(|(_, most)| most.parse().ok());
            Some((name, most.unwrap_or(i64::MAX)))
        })
        .collect()
}

/// The first answer each line allows, preferring an option the character `holds`.
fn answers(lines: &[String], holds: impl Fn(&str) -> bool) -> J {
    // Two lists the refusal says to answer with each other in mind: nothing goes into both.
    let together: Vec<(&str, &str)> = lines
        .iter()
        .filter_map(|line| {
            let rest = line.strip_prefix("What ")?.strip_suffix('.')?;
            rest.split_once(" allows depends on the answer to ")
        })
        .collect();
    let lines: Vec<Told<'_>> = lines.iter().filter_map(|line| told(line)).collect();
    let mut picks = json!({});
    loop {
        let open = lines.iter().find(|line| {
            answered(&picks, line.key).is_none()
                && !line.how.starts_with("optional")
                && ["one of ", "a list of ", "a mapping "].iter().any(|how| line.how.starts_with(how))
                && line.under.iter().all(|(choice, options)| {
                    let picked = answered(&picks, choice);
                    let one = picked.and_then(|picked| picked.as_str().or(picked[0].as_str()));
                    one.is_some_and(|picked| options.contains(&picked))
                })
        });
        let Some(line) = open else { return picks };
        // The options may run over several lines.
        let mut offered = Vec::new();
        for more in lines.iter().filter(|more| more.key == line.key && more.under == line.under) {
            let list = if more.more {
                Some(more.how)
            } else if let Some(count) = more.how.strip_prefix("a list of ") {
                count.split_once(" of ").map(|(_, list)| list)
            } else if let Some(points) = more.how.strip_prefix("a mapping ") {
                points.split_once(", over ").map(|(_, list)| list)
            } else {
                more.how.strip_prefix("one of ")
            };
            let list = list.unwrap_or(more.how);
            offered.extend(options(list));
        }
        for (choice, other) in &together {
            let taken = match line.key.split('.').next() {
                Some(key) if key == *choice => &picks[*other],
                Some(key) if key == *other => &picks[*choice],
                _ => continue,
            };
            let taken = taken.to_string();
            offered.retain(|(id, _)| !taken.contains(&format!("\"{id}\"")));
        }
        let answer = if line.how.starts_with("one of ") {
            let held = offered.iter().find(|(id, _)| holds(id)).or(offered.first());
            json!(held.map(|(id, _)| *id))
        } else if let Some(rest) = line.how.strip_prefix("a list of ") {
            let count = rest.split(' ').next().and_then(|count| count.parse().ok()).unwrap_or(0);
            json!(offered.iter().take(count).map(|(id, _)| *id).collect::<Vec<_>>())
        } else {
            let mut left: i64 = line
                .how
                .split_once("exactly ")
                .and_then(|(_, rest)| rest.split(',').next())
                .and_then(|points| points.parse().ok())
                .unwrap_or(0);
            let mut spread = json!({});
            for (id, most) in &offered {
                let points = left.min(*most);
                if points > 0 {
                    spread[*id] = json!(points);
                    left -= points;
                }
            }
            spread
        };
        match line.key.split_once('.') {
            None => picks[line.key] = answer,
            Some((choice, row)) => picks[choice][row] = answer,
        }
    }
}

fn answered<'a>(picks: &'a J, key: &str) -> Option<&'a J> {
    match key.split_once('.') {
        None => picks.get(key),
        Some((choice, row)) => picks.get(choice)?.get(row),
    }
}

#[test]
fn a_reader_answers_from_the_lines_alone() {
    let lines = [
        "Still to choose: Class.",
        "Give every answer together in input 'picks', keyed by choice id. The open choices are:",
        "class: one of bard, fighter, ranger (Ranger of the Wild).",
        "If class is bard or fighter, hit_points: one of fixed (the fixed 5), roll.",
        "If class is fighter, swap.one: optional, a list of at most 1 of shield, spear.",
        "If class is fighter, mastery.first: a list of 2 of club,",
        "If class is fighter, mastery.first, more: flail with club, dagger, sling.",
        "If class is fighter and mastery.first is club, polish: one of oil, wax.",
        "If class is fighter, spare: a list of 1 of dagger, sling.",
        "What spare allows depends on the answer to mastery.",
        "If class is fighter and hit_points is fixed, increase: a mapping from option to points that spends exactly 2, over strength at most 1, wisdom at most 2.",
    ]
    .map(str::to_owned);
    assert_eq!(
        answers(&lines, |id| id == "fighter"),
        json!({"class": "fighter", "hit_points": "fixed", "mastery": {"first": ["club", "dagger"]},
               "polish": "oil", "spare": ["sling"],
               "increase": {"strength": 1, "wisdom": 1}})
    );
}
