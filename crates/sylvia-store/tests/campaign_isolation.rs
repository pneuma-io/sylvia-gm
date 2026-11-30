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
