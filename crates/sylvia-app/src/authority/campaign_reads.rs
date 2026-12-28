//! Reuse the previous campaign reads within one owner. The store thread still orders every
//! lookup with writes. Only history-only appends can leave these three reads unchanged.
//! Never reuse an action decision or the catalog itself: transition checks, exposure and
//! the execution revision check still run on every call.

use super::{advancement, snapshots};
use std::sync::{Arc, Mutex, PoisonError};
use sylvia_domain::authority::{CampaignDisplaySnapshot, CampaignHead, ModelDecisionBoundary};
use sylvia_store::display_changes::{display_changes, DisplayChanges};
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

type Visible = (CampaignDisplaySnapshot, Option<ModelDecisionBoundary>);

#[derive(Default)]
struct Last {
    key: Option<(String, DisplayChanges)>,
    head: Option<CampaignHead>,
    visible: Option<Visible>,
    offers: Option<advancement::LevelUpOffers>,
}

impl Last {
    fn select(&mut self, id: &str, mut changes: DisplayChanges) {
        // Even a mechanic behind a held presentation point changes the GM's view.
        changes.messages = 0;
        if self.key.as_ref().is_none_or(|(campaign, stamp)| campaign != id || *stamp != changes) {
            *self = Self { key: Some((id.to_owned(), changes)), ..Self::default() };
        }
    }
}

/// One store and one campaign at a time. Copies share the same bounded entry.
#[derive(Clone)]
pub struct CampaignReads {
    store: StoreHandle,
    last: Arc<Mutex<Last>>,
}

impl std::fmt::Debug for CampaignReads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CampaignReads").finish_non_exhaustive()
    }
}

impl CampaignReads {
    pub fn new(store: StoreHandle) -> Self {
        Self { store, last: Arc::default() }
    }

    async fn read<T: Send + 'static>(
        &self,
        campaign_id: &str,
        read: impl FnOnce(&AuthorityStore, &str, &mut Last) -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        let _operation = self.store.operation()?;
        let id = campaign_id.to_owned();
        let last = Arc::clone(&self.last);
        self.store
            .call(move |store| {
                let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
                last.select(&id, display_changes());
                read(store, &id, &mut last)
            })
            .await
    }

    pub async fn campaign_head(&self, campaign_id: &str) -> StoreResult<CampaignHead> {
        self.read(campaign_id, |store, id, last| {
            if let Some(head) = &last.head {
                return Ok(head.clone());
            }
            let head = store.campaign_head(id)?;
            last.head = Some(head.clone());
            Ok(head)
        })
        .await
    }

    pub async fn model_context_snapshot(&self, campaign_id: &str) -> StoreResult<Visible> {
        self.read(campaign_id, |store, id, last| {
            if let Some(visible) = &last.visible {
                return Ok(visible.clone());
            }
            let visible = snapshots::model_context_on(store, id)?;
            last.visible = Some(visible.clone());
            Ok(visible)
        })
        .await
    }

    /// Only the display may reuse offers. Taking a level always goes through a fresh read.
    pub async fn level_up_offers(
        &self,
        campaign_id: &str,
    ) -> Result<advancement::LevelUpOffers, super::actions::ActionError> {
        let (offers, faults) = self
            .read(campaign_id, |store, id, last| {
                let mut faults = super::level_trial::Faults::new();
                if let Some(offers) = &last.offers {
                    return Ok((offers.clone(), faults));
                }
                let (offers, complete) = advancement::offers_on(store, id, &mut faults)?;
                if complete {
                    last.offers = Some(offers.clone());
                }
                Ok((offers, faults))
            })
            .await?;
        advancement::keep_faults(&self.store, faults);
        Ok(offers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_history_appends_keep_the_previous_campaign_reads() {
        let start = DisplayChanges { epoch: 1, messages: 7, campaign: 3, gated: 4 };
        let mut last = Last::default();
        last.select("a", start);
        last.offers = Some(vec![]);
        last.select("a", DisplayChanges { messages: 11, ..start });
        assert_eq!(last.offers, Some(vec![]));
        for (id, next) in [
            ("b", start),
            ("a", DisplayChanges { epoch: 2, ..start }),
            ("a", DisplayChanges { campaign: 4, ..start }),
            ("a", DisplayChanges { gated: 5, ..start }),
        ] {
            last.select("a", start);
            last.offers = Some(vec![]);
            last.select(id, next);
            assert!(last.offers.is_none(), "{id} {next:?}");
        }
    }
}
