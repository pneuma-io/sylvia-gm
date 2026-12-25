//! The safety net under the results that say what was shown: a passage that tells the passage before it
//! again, word for word, before it goes on. Only what is new is shown.
//!
//! It holds inside one response, between a passage and the one shown just before it. The whole of that
//! earlier passage must be there, in the same voices, before anything is dropped, and at least two whole
//! sentences of it: a passage that only begins alike, or a line said again on purpose, is left alone.

use sylvia_base::{Json, JsonMap};

/// The fewest whole sentences that count as telling a passage again rather than a line repeated.
const FEWEST_SENTENCES: usize = 2;

fn text(block: &JsonMap) -> &str {
    block.get("text").and_then(Json::as_str).unwrap_or_default()
}

/// Whether two blocks are the same kind, said by the same speaker.
fn same_voice(one: &JsonMap, other: &JsonMap) -> bool {
    let voice = |block: &JsonMap| {
        let mut voice = block.clone();
        voice.shift_remove("text");
        voice
    };
    voice(one) == voice(other)
}

/// A word without the punctuation that closes it.
fn bare(word: &str) -> &str {
    word.trim_end_matches(|letter: char| !letter.is_alphanumeric())
}

/// Whether a sentence ends with `word`. A short capitalised word with a full stop may be a title
/// ("Mr."), so it doesn't count as one.
fn ends_sentence(word: &str) -> bool {
    let said = word.trim_end_matches(['"', '\'', '”', '’', '»', ')', ']', '*', '_']);
    let title = said.ends_with('.')
        && bare(said).chars().count() <= 3
        && bare(said).chars().next().is_some_and(char::is_uppercase);
    said.ends_with(['.', '!', '?', '…']) && !title
}

/// `passage` without the leading sentences that tell `last`, the passage shown just before it, again.
/// Empty when there is nothing new in it.
pub fn not_told_yet(last: &[JsonMap], passage: Vec<JsonMap>) -> Vec<JsonMap> {
    let Some((closing, earlier)) = last.split_last() else { return passage };
    if passage.len() < last.len() || !last.iter().zip(&passage).all(|(one, other)| same_voice(one, other)) {
        return passage;
    }
    let words = |block: &JsonMap| text(block).split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let mut sentences = 0;
    for (shown, again) in earlier.iter().zip(&passage) {
        let again = words(again);
        if words(shown) != again {
            return passage;
        }
        sentences += again.iter().filter(|word| ends_sentence(word)).count();
    }
    // The last block may go on: its last sentence closed with a full stop where the new one has "and".
    let (shown, again) = (words(closing), words(&passage[earlier.len()]));
    let Some((last_word, before)) = shown.split_last() else { return passage };
    if again.len() < shown.len()
        || again[..before.len()] != *before
        || bare(&again[before.len()]) != bare(last_word)
    {
        return passage;
    }
    let whole = again == shown;
    let as_shown = if again[before.len()] == *last_word { shown.len() } else { before.len() };
    let narration = passage[earlier.len()].get("kind").and_then(Json::as_str) == Some("narration");
    // Whole sentences go, so what stays starts where a sentence does; speech goes whole or not at all.
    let told = match (whole, narration) {
        (true, _) => again.len(),
        (false, true) => {
            again[..as_shown].iter().rposition(|word| ends_sentence(word)).map_or(0, |last| last + 1)
        }
        (false, false) => 0,
    };
    sentences += again[..told].iter().filter(|word| ends_sentence(word)).count();
    if sentences < FEWEST_SENTENCES {
        return passage;
    }
    let mut blocks = passage.into_iter().skip(earlier.len());
    let mut rest = Vec::new();
    if let Some(mut block) = blocks.next().filter(|_| told < again.len()) {
        let mut left = text(&block);
        for _ in 0..told {
            left = left.trim_start();
            left = &left[left.find(char::is_whitespace).unwrap_or(left.len())..];
        }
        let left = left.trim_start().to_owned();
        block.insert("text".into(), Json::String(left));
        rest.push(block);
    }
    rest.extend(blocks);
    rest
}

#[cfg(test)]
mod tests {
    use super::not_told_yet;
    use serde_json::json;
    use sylvia_base::{Json, JsonMap};

    fn passage(blocks: Json) -> Vec<JsonMap> {
        blocks.as_array().unwrap().iter().map(|block| block.as_object().unwrap().clone()).collect()
    }

    fn told(text: &str) -> Vec<JsonMap> {
        passage(json!([{"kind": "narration", "text": text}]))
    }

    const SHOWN: &str = "The wolf turns its head. It has your scent. It comes across the grass at you.";

    #[test]
    fn a_longer_telling_goes_on_from_the_first() {
        let shown = told(SHOWN);
        assert_eq!(not_told_yet(&shown, told(&format!("{SHOWN} It lunges."))), told("It lunges."));
        // Its last sentence is told whole, so the story still reads.
        let longer =
            "The wolf turns its head. It has your scent. It comes across the grass at you, and lunges.";
        assert_eq!(not_told_yet(&shown, told(longer)), told("It comes across the grass at you, and lunges."));
        // Where a line is broken is no difference.
        let broken = format!("{}\n\nIt lunges.", SHOWN.replace(". ", ".\n"));
        assert_eq!(not_told_yet(&shown, told(&broken)), told("It lunges."));
        assert_eq!(not_told_yet(&shown, shown.clone()), Vec::<JsonMap>::new());
    }

    #[test]
    fn speech_is_told_again_whole_or_not_at_all() {
        let line = |words: &str| json!({"kind": "npc_dialogue", "speaker_name": "Orlo", "text": words});
        let tale = |words: &str| json!({"kind": "narration", "text": words});
        let shown = passage(json!([tale("Orlo looks up. He is pale."), line("Run. Now.")]));
        let again = passage(json!([tale("Orlo looks up. He is pale."), line("Run. Now."), tale("You run.")]));
        assert_eq!(not_told_yet(&shown, again), passage(json!([tale("You run.")])));
        let more = passage(json!([tale("Orlo looks up. He is pale."), line("Run. Now. Go!")]));
        assert_eq!(not_told_yet(&shown, more), passage(json!([line("Run. Now. Go!")])));
        // Another speaker says the same words.
        let mut other = again_by(&shown, "Nessa");
        other.extend(told("You run."));
        assert_eq!(not_told_yet(&shown, other.clone()), other);
    }

    fn again_by(shown: &[JsonMap], speaker: &str) -> Vec<JsonMap> {
        let mut blocks = shown.to_vec();
        blocks[1].insert("speaker_name".into(), json!(speaker));
        blocks
    }

    #[test]
    fn a_passage_that_only_begins_alike_is_left_alone() {
        let shown = told(SHOWN);
        for other in [
            "The wolf turns its head. It has lost you.",
            "The wolf turns its head. It has your scent. It waits.",
            "The wolf turns its head.",
            "It lunges. The wolf turns its head. It has your scent. It comes across the grass at you.",
        ] {
            assert_eq!(not_told_yet(&shown, told(other)), told(other));
        }
        // A short line said again is the Game Master's to repeat.
        assert_eq!(
            not_told_yet(&told("The bell tolls."), told("The bell tolls. You count four.")),
            told("The bell tolls. You count four.")
        );
        // A title's full stop ends no sentence.
        let shown = told("It rains. You wait for Mr. Hale.");
        let longer = "It rains. You wait for Mr. Hale and his dog.";
        assert_eq!(not_told_yet(&shown, told(longer)), told(longer));
        assert_eq!(not_told_yet(&[], told(SHOWN)), told(SHOWN));
    }
}
