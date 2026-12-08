//! The GM provider session adapter, built in one place for every owner path that needs one
//! (a session input, a DM session's start, a manual retry and the campaign preflight).

use std::sync::Arc;
use sylvia_agent::owner_port::OpeningReads;
use sylvia_agent::provider_session::context::ProviderSessionAdapter;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_provider::config::env::Environment;
use sylvia_provider::Provider;

/// `ProviderSessionAdapter(...)`, as each owner path builds it, with the
/// [`SILENCE_SECONDS`](sylvia_provider::types::SILENCE_SECONDS) request timeout.
///
/// With the test-only `fixed-ids` feature, a process whose environment sets
/// [`fixed_ids::SEED_VARIABLE`] draws the adapter's `uuid4().hex` identities (actions, calls,
/// inferences, transitions) from one fixed sequence instead, so the comparison sessions can
/// play combat, whose initiative is seeded from action identities.
#[allow(clippy::too_many_arguments)]
pub(crate) fn provider_adapter(
    reads: Arc<dyn OpeningReads>,
    provider: Arc<dyn Provider>,
    owner_id: &str,
    gm_system_prompt: Option<String>,
    campaign_plan_text: Option<String>,
    campaign_plan: Option<JsonMap>,
    campaign_knowledge: Option<JsonMap>,
    environment: &Environment,
) -> CodedResult<ProviderSessionAdapter> {
    let adapter = ProviderSessionAdapter::new(
        reads,
        provider,
        owner_id,
        gm_system_prompt,
        sylvia_provider::types::SILENCE_SECONDS,
        campaign_plan_text,
        campaign_plan,
        campaign_knowledge,
        environment,
    )?;
    #[cfg(feature = "fixed-ids")]
    if let Ok(seed) = std::env::var(fixed_ids::SEED_VARIABLE) {
        return Ok(adapter.with_ids(Arc::new(move || fixed_ids::draw(&seed))));
    }
    Ok(adapter)
}

/// Fixed identities for the comparison sessions. Never in a shipped build: check.sh refuses a
/// shipped dependency graph that enables the feature. Python's side is
/// `crates/sylvia-compare/fixtures/fixed-ids/owner.py`, which draws the same sequence.
#[cfg(feature = "fixed-ids")]
pub(crate) mod fixed_ids {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// The environment variable that holds the seed.
    pub(crate) const SEED_VARIABLE: &str = "SYLVIA_GM_FIXED_IDS";

    /// The process's next draw: one sequence for every adapter, as Python's patched modules
    /// share one.
    static NEXT: AtomicU64 = AtomicU64::new(0);

    /// The next identity of the process's sequence.
    pub(crate) fn draw(seed: &str) -> String {
        fixed_id(seed, NEXT.fetch_add(1, Ordering::SeqCst))
    }

    /// Draw `n`: `uuid.UUID(bytes=sha256(f"{seed}:{n}")[:16], version=4).hex`.
    pub(crate) fn fixed_id(seed: &str, n: u64) -> String {
        let digest = Sha256::digest(format!("{seed}:{n}").as_bytes());
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        hex::encode(bytes)
    }

    #[cfg(test)]
    mod tests {
        use super::fixed_id;

        #[test]
        fn fixed_ids_are_pythons_version_4_values() {
            // Python: `uuid.UUID(bytes=hashlib.sha256(b"combat:0").digest()[:16], version=4).hex`.
            assert_eq!(fixed_id("combat", 0), "555285c057ad4b1b91b1de204f80d5f3");
            assert_eq!(fixed_id("combat", 1), "590f97f0fb3c40bb8276189c466bacf1");
        }
    }
}
