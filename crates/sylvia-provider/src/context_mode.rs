//! The parts of the GM context ledger that providers read (they cannot depend on the agent
//! crate); the ledger itself is `sylvia-agent`'s, which re-exports this module. GM play always
//! assembles its request through the ledger (differences D43).
//!
//! [`LEDGER_REQUEST`] is Python's task-scoped `ContextVar`: the ledger marks the one request it
//! has just built, and a provider reads (and the ChatGPT runtime clears) the mark. Here it is a
//! tokio task-local, opened per provider round by [`with_ledger_request_scope`], as each Python
//! round runs in its own task with a copy of the context. Outside a scope it reads as unset and
//! a set does nothing, which is the `ContextVar`'s default `False`.

use std::cell::RefCell;
use std::future::Future;

/// The request assembly a ledger journal records.
pub const LEDGER_MODE: &str = "ledger";
/// `ANTHROPIC_API_ROUTE`: the first-party Claude API connection.
pub const ANTHROPIC_API_ROUTE: &str = "anthropic_api";
/// `CONTINUE_LABEL`.
pub const CONTINUE_LABEL: &str = "SYLVIA_GM_CONTINUE";
/// `CONTINUE_RECORD_TEXT`: the continue record's text after its seal.
pub const CONTINUE_RECORD_TEXT: &str = "SYLVIA_GM_CONTINUE (application invocation, not player speech): Continue the \
                                        response to the saved Sylvia conversation, using the committed tool results \
                                        above.";

/// `gm_route(transport, provider_key)`: the route the shipped defaults are keyed by, the
/// transport or a named connection.
pub fn gm_route(transport: Option<&str>, provider_key: Option<&str>) -> String {
    match (provider_key.unwrap_or(""), transport.unwrap_or("")) {
        ("anthropic", "anthropic_messages") => ANTHROPIC_API_ROUTE.into(),
        (_, transport) => transport.into(),
    }
}

tokio::task_local! {
    /// `LEDGER_REQUEST`: `None` is Python's `False`; a mark is the exchange id.
    static LEDGER_REQUEST: RefCell<Option<String>>;
}

/// Run `future` with its own, unset ledger-request mark.
pub async fn with_ledger_request_scope<F: Future>(future: F) -> F::Output {
    LEDGER_REQUEST.scope(RefCell::new(None), future).await
}

/// `LEDGER_REQUEST.set(value)`; outside a scope, nothing.
pub fn set_ledger_request(value: Option<String>) {
    let _ = LEDGER_REQUEST.try_with(|mark| *mark.borrow_mut() = value);
}

/// `LEDGER_REQUEST.get()`.
pub fn ledger_request() -> Option<String> {
    LEDGER_REQUEST.try_with(|mark| mark.borrow().clone()).ok().flatten()
}

/// `get()` then `set(False)`: the ChatGPT runtime's one-request read.
pub fn take_ledger_request() -> Option<String> {
    LEDGER_REQUEST.try_with(|mark| mark.borrow_mut().take()).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_ledger_mark_lives_in_its_scope() {
        set_ledger_request(Some("ignored".into()));
        assert_eq!(ledger_request(), None);
        with_ledger_request_scope(async {
            assert_eq!(ledger_request(), None);
            set_ledger_request(Some("audit-1".into()));
            assert_eq!(ledger_request().as_deref(), Some("audit-1"));
            assert_eq!(take_ledger_request().as_deref(), Some("audit-1"));
            assert_eq!(ledger_request(), None);
        })
        .await;
    }
}
