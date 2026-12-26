//! A chat's saved history as the page shows it: one page of its records, whatever answers the chat.

use crate::owner_json::{json_value, session_messages_value};
use crate::params::{params, store_error, Param};
use crate::CommandHost;
use sylvia_app::authority::campaign_reads::CampaignReads;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_domain::session::{SessionMessage, SessionRecord};

/// A history page's `before_sequence` or `limit`, as the store reads it: an integer (not a
/// bool) passes as itself; anything else is given a value the store refuses. An integer beyond
/// 64 bits keeps its sign: a positive cursor past every sequence reads from the end, a limit past
/// 200 is refused.
fn page_integer(value: &Json, refused: i64) -> i64 {
    match value {
        Json::Number(number) if number.is_i64() => number.as_i64().unwrap_or(refused),
        Json::Number(number) if number.is_u64() => i64::MAX,
        _ => refused,
    }
}

/// A history page's `before_sequence`: none when absent or null.
pub struct PageCursor(pub Option<i64>);

impl Param for PageCursor {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        Ok(Self(value.filter(|value| !value.is_null()).map(|value| page_integer(value, 0))))
    }
}

/// A history page's `limit`: 50 when absent.
pub struct PageLimit(pub i64);

impl Param for PageLimit {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        Ok(Self(value.map_or(50, |value| page_integer(value, 0))))
    }
}

params! {
    pub struct SessionHistoryPage { session_id: String, before_sequence: PageCursor, limit: PageLimit }
}

/// The history's saved TALK lines without their speakers' identities. The history keeps a line as
/// it was saved; the page takes a speaker's identity only from the player projection, which labels
/// each line as its speaker is shown now and never carries a hidden speaker's identity.
fn without_saved_speaker_identities(messages: &mut Json) {
    let Json::Array(messages) = messages else { return };
    for message in messages.iter_mut() {
        if message["kind"] != "canonical_reference" || message["content"]["event_type"] != "talk" {
            continue;
        }
        if let Some(payload) = message.pointer_mut("/content/safe_payload") {
            sylvia_domain::authority::without_speaker_identities(payload);
        }
    }
}

/// Saved messages as the page is given them: each as the owner replies with it, no TALK line with a
/// speaker's identity.
pub fn shown_messages(messages: &[SessionMessage]) -> CodedResult<Json> {
    let mut shown = session_messages_value(messages)?;
    without_saved_speaker_identities(&mut shown);
    Ok(shown)
}

/// One page of a chat's saved history.
pub struct HistoryPage {
    pub session: SessionRecord,
    pub messages: Vec<SessionMessage>,
    /// The page's other fields, in reply order, with no Builder question yet.
    pub fields: JsonMap,
    /// Messages that may hold a Builder question; who runs the Builder says which do.
    pub builder_question_messages: Vec<SessionMessage>,
}

/// Reads one page of `session_id`'s history.
pub async fn history_page(
    ctx: &CommandHost,
    reads: &CampaignReads,
    session_id: &str,
    before: Option<i64>,
    limit: i64,
) -> CodedResult<HistoryPage> {
    let mut fields = JsonMap::new();
    let id = session_id.to_owned();
    let _operation = ctx.operation()?;
    let page = ctx
        .store
        .call(move |store| store.session_history_page(&id, before, limit))
        .await
        .map_err(store_error)?;
    let number = |value: Option<i64>| value.map_or(Json::Null, Json::from);
    let records = |records: &[JsonMap]| -> CodedResult<Json> {
        Ok(Json::Array(
            records
                .iter()
                .map(|record| json_value(&Json::Object(record.clone())))
                .collect::<CodedResult<_>>()?,
        ))
    };
    fields.insert("next_before_sequence".into(), number(page.next_before_sequence));
    fields.insert("latest_sequence".into(), number(page.latest_sequence));
    fields.insert("latest_user_sequence".into(), number(page.latest_user_sequence));
    fields.insert("launch_messages".into(), session_messages_value(&page.launch_messages)?);
    fields.insert("latest_canonical_sequence".into(), number(page.latest_canonical_sequence));
    fields.insert("act_markers".into(), records(&page.act_markers)?);
    fields.insert(
        "campaign_ending".into(),
        match &page.campaign_ending {
            Some(ending) => json_value(&Json::Object(ending.clone()))?,
            None => Json::Null,
        },
    );
    fields.insert("campaign_endings".into(), records(&page.campaign_endings)?);
    // Kept in this place for the caller that has Builder questions to show.
    fields.insert("builder_question_messages".into(), Json::Array(Vec::new()));
    // Each player character's earned level, for the story's level-up card.
    let offers = match page.session.campaign_id() {
        Some(campaign_id) => reads
            .level_up_offers(campaign_id)
            .await
            .map_err(sylvia_app::authority::actions::ActionError::into_coded)?,
        None => Vec::new(),
    };
    fields.insert("level_up_offers".into(), records(&offers)?);
    // What the player can do now, only when the story leaves them no turn of their own.
    if let Some(campaign_id) = page.session.campaign_id() {
        let next = sylvia_app::authority::whats_next::whats_next(&ctx.store, session_id, campaign_id);
        if let Some(next) = next.await.map_err(store_error)? {
            fields.insert("whats_next".into(), Json::Object(next));
        }
    }
    Ok(HistoryPage {
        session: page.session,
        messages: page.messages,
        fields,
        builder_question_messages: page.builder_question_messages,
    })
}

#[cfg(test)]
mod tests {
    use super::without_saved_speaker_identities;
    use serde_json::json;

    /// The history gives the page no speaker's identity: only the player projection does, labelled
    /// as each speaker is shown now.
    #[test]
    fn the_history_gives_no_speaker_identity() {
        let line = |speaker_id: &str, label: &str| json!({"kind": "npc_dialogue", "speaker_id": speaker_id, "speaker_label": label, "text": "Psst."});
        let mut messages = json!([
            {"kind": "canonical_reference", "canonical_sequence": 4, "content": {
                "event_type": "talk", "visibility": "player_safe",
                "safe_payload": {"text": "Unknown speaker: Psst.\n\nMara: Psst.", "response_blocks": [
                    line("smuggler", "Unknown speaker"), line("mara", "Mara")]}}},
            {"kind": "user", "canonical_sequence": null, "content": {"text": "speaker_id stays in what I wrote"}},
        ]);
        let before = messages.clone();
        without_saved_speaker_identities(&mut messages);
        let blocks = &messages[0]["content"]["safe_payload"]["response_blocks"];
        assert_eq!(
            blocks[0],
            json!({"kind": "npc_dialogue", "speaker_label": "Unknown speaker", "text": "Psst."})
        );
        assert_eq!(blocks[1], json!({"kind": "npc_dialogue", "speaker_label": "Mara", "text": "Psst."}));
        assert!(!messages.to_string().contains("smuggler"));
        assert_eq!(messages[1], before[1], "other messages are left as they are");
    }
}
