//! `test_cross_campaign_lanes_state_chronology_and_idempotency_are_isolated`, the scheduling half:
//! one campaign's lane, work and package transition never hold up another campaign's, while the
//! same campaign's lane still serializes. (Action, idempotency and event lookups are keyed by
//! campaign in every query, `WHERE campaign_id = ? AND ...`, and compared with Python by
//! `actions.rs`.)

use std::time::Duration;
use sylvia_domain::authority::LifecycleState;
use sylvia_store::lanes::OwnerLanes;

const PROMPT: Duration = Duration::from_millis(500);

async fn active() -> sylvia_store::StoreResult<LifecycleState> {
    Ok(LifecycleState::Active)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_campaigns_lane_and_work_do_not_hold_up_another() {
    let lanes = OwnerLanes::default();
    let first_lane = lanes.owner.acquire("campaign-isolation-a").await;
    let first_work = lanes.work.begin("campaign-isolation-a", active).await.unwrap();

    // The other campaign's lane, work and transition are admitted at once.
    let second_lane = tokio::time::timeout(PROMPT, lanes.owner.acquire("campaign-isolation-b"))
        .await
        .expect("the second campaign's lane is free");
    let second_work = lanes.work.begin("campaign-isolation-b", active).await.unwrap();
    drop(second_work);
    let transition = lanes.work.reserve_transition("campaign-isolation-b").await.expect("b is idle");
    drop(transition);
    drop(second_lane);

    // The first campaign's own lane waits, and its transition is refused while its work runs.
    assert!(
        tokio::time::timeout(PROMPT, lanes.owner.acquire("campaign-isolation-a")).await.is_err(),
        "the same campaign's lane serializes"
    );
    let refused = lanes.work.reserve_transition("campaign-isolation-a").await.map(drop).unwrap_err();
    assert_eq!(refused.rejection().map(|coded| coded.code).as_deref(), Some("campaign_work_in_progress"));
    drop(first_work);
    drop(first_lane);
    let again =
        tokio::time::timeout(PROMPT, lanes.owner.acquire("campaign-isolation-a")).await.expect("released");
    drop(again);
}

/// `test_f3_transition_reservation_rejects_new_action_narration_retry_and_catalog_admission`: while
/// a package transition is reserved, new work (an action, narration or retry: each begins campaign
/// work) and admission (the catalog) are refused, and so is a second transition; each refusal in
/// Python's words (`_begin_campaign_work`, `_ensure_campaign_not_transitioning`,
/// `_reserve_campaign_transition`). Released, the campaign takes work again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reserved_transition_refuses_new_work_admission_and_another_transition() {
    let lanes = OwnerLanes::default();
    let transition = lanes.work.reserve_transition("campaign-transition").await.expect("idle");
    let refusal = |error: sylvia_store::StoreError| {
        let coded = error.rejection().expect("a refusal");
        (coded.code, coded.message)
    };
    let work = lanes.work.begin("campaign-transition", active).await.map(drop).unwrap_err();
    assert_eq!(
        refusal(work),
        (
            "package_transition_in_progress".to_owned(),
            "Campaign package transition blocks new work".to_owned()
        )
    );
    let admission = lanes.work.ensure_not_transitioning("campaign-transition").unwrap_err();
    assert_eq!(
        refusal(admission),
        (
            "package_transition_in_progress".to_owned(),
            "Campaign package transition blocks admission".to_owned()
        )
    );
    let again = lanes.work.reserve_transition("campaign-transition").await.map(drop).unwrap_err();
    assert_eq!(
        refusal(again),
        ("command_rejected".to_owned(), "Campaign package transition is already in progress".to_owned())
    );
    // Another campaign is not held up.
    drop(lanes.work.begin("campaign-elsewhere", active).await.expect("another campaign works"));
    drop(transition);
    drop(lanes.work.begin("campaign-transition", active).await.expect("released"));
    lanes.work.ensure_not_transitioning("campaign-transition").expect("released");
}
