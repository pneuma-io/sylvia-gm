//! The player's card on the practice Ruleset: the answers that stand, what is still to choose, and a
//! level that waits.

use super::super::card::Card;
use super::*;

fn changed(runtime: &str, from: &str, to: &str) -> String {
    let changed = runtime.replacen(from, to, 1);
    assert_ne!(changed, runtime, "{from}");
    changed
}

/// The practice Ruleset whose card starts on `default` for the oath.
fn starting_on(default: &str) -> Rules {
    let from = "      when: definitions.ranks[next_level].oath == true";
    declared_rules(&changed(RUNTIME, from, &format!("      default: {default}\n{from}")))
}

fn card(rules: &Rules, character: &Character, picks: Json) -> Card {
    rules.card(Stage::Advancement, character, &picks, &campaign())
}

#[test]
fn a_card_keeps_the_answers_that_stand_and_drops_the_rest() {
    let (rules, ash) = (rules(), created());
    let shown = |picks: Json| {
        let card = card(&rules, &ash, picks);
        (card.picks, card.missing, card.ready)
    };
    let missing = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    assert_eq!(shown(json!({})), (json!({}), missing(&["oath"]), false));
    let whole = json!({"oath": "mend", "boon": "salve"});
    assert_eq!(shown(whole.clone()), (whole, Vec::new(), true));
    // The warding oath asks for no boon, so the boon goes with the mending oath.
    assert_eq!(shown(json!({"oath": "ward", "boon": "salve"})), (json!({"oath": "ward"}), Vec::new(), true));
    // An option another answer closed, or one the rules don't have, is no answer.
    for boon in ["bulwark", "crown"] {
        let shown = shown(json!({"oath": "mend", "boon": boon}));
        assert_eq!(shown, (json!({"oath": "mend"}), missing(&["boon"]), false), "{boon}");
    }
    let mut fourth = created();
    fourth.state["rank"] = json!(3);
    let card = card(&rules, &fourth, json!({"drop": ["debt", "grudge"]}));
    assert_eq!((card.picks, card.ready), (json!({"drop": ["debt"]}), true));
}

/// The card starts on a choice's `default`; the action asks for the answer all the same.
#[test]
fn a_card_starts_on_the_default_and_the_action_never_does() {
    let (rules, ash) = (starting_on("\"'mend'\""), created());
    let first = card(&rules, &ash, json!({}));
    assert_eq!((first.picks, first.missing), (json!({"oath": "mend"}), vec!["boon".to_owned()]));
    assert_eq!(first.offer.choices[0].default, Some(json!("mend")));
    let changed = card(&rules, &ash, json!({"oath": "ward"}));
    assert_eq!((changed.picks, changed.ready), (json!({"oath": "ward"}), true));
    let findings = rules.check(Stage::Advancement, &ash, &json!({}), &campaign());
    assert_eq!(codes(&findings), ["choice_missing"], "{findings:?}");
}

/// A `default` that can't be read, or names no option, leaves the choice to the player.
#[test]
fn a_default_that_cannot_be_used_leaves_the_choice_open() {
    let ash = created();
    for (default, defects) in
        [("facts.oath_label + 1", vec!["ruleset_default"]), ("\"'crown'\"", Vec::new()), ("null", Vec::new())]
    {
        let card = card(&starting_on(default), &ash, json!({}));
        assert_eq!(codes(&card.offer.findings), defects, "{default}");
        assert_eq!((card.picks, card.missing), (json!({}), vec!["oath".to_owned()]), "{default}");
        assert_eq!(card.offer.reason, None, "{default}");
    }
}

#[test]
fn an_option_says_a_few_characters_at_its_edge() {
    let from = "options: {from: definitions.oaths, label: option.name}";
    let to = "options: {from: definitions.oaths, label: option.name, aside: \"if(option.grants_boon, '+1', null)\"}";
    let rules = declared_rules(&changed(RUNTIME, from, to));
    let card = card(&rules, &created(), json!({}));
    let asides: Vec<_> = card.offer.choices[0]
        .options
        .iter()
        .map(|option| (option.id.as_str(), option.aside.as_deref()))
        .collect();
    assert_eq!(asides, [("mend", Some("+1")), ("ward", None)]);
}

/// A level that is earned waits for whatever else closes it. One that isn't earned doesn't wait.
#[test]
fn an_earned_level_waits_while_something_else_closes_it() {
    let marks =
        "      reason: 'Rank {next_level} needs more marks than this wanderer has ({state.marks}).'\n";
    let fight = "    - {condition: campaign.combat == null, reason: Finish the fight first.}\n";
    let rules = declared_rules(&changed(&with_award(MARKS_AWARD), marks, &format!("{marks}{fight}")));
    let shown = |character: &Character, campaign: &Json| {
        let card = rules.card(Stage::Advancement, character, &json!({"oath": "ward"}), campaign);
        (card.offer.open, card.offer.waiting, card.offer.reason, card.ready)
    };
    let (ash, mut poor) = (created(), created());
    poor.state["marks"] = json!(0);
    let fighting = json!({"starting_marks": 20, "combat": {"round": 1}});
    assert_eq!(shown(&ash, &campaign()), (true, false, None, true));
    let why = Some("Finish the fight first.".to_owned());
    assert_eq!(shown(&ash, &fighting), (false, true, why, false));
    for campaign in [campaign(), fighting] {
        let (open, waiting, _, ready) = shown(&poor, &campaign);
        assert_eq!((open, waiting, ready), (false, false, false));
    }
}

/// A character with more than one level earned is told how far they go, as far as the rules allow.
#[test]
fn a_card_says_the_highest_level_already_earned() {
    let rules = declared_rules(&with_award(MARKS_AWARD));
    let mut ash = created();
    let mut earned = |marks: i64| {
        ash.state["marks"] = json!(marks);
        rules.card(Stage::Advancement, &ash, &json!({}), &campaign()).offer.earned_level
    };
    assert_eq!(earned(0), None);
    // Rank 3 takes 5 marks and rank 4, the last, 8.
    assert_eq!([5, 7, 8, 100].map(earned), [Some(3), Some(3), Some(4), Some(4)]);
}
