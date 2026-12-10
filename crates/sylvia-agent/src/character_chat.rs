//! `application/character_chat.py`'s `collect_reply`: the one provider call of a character
//! chat. The chat itself (its files, persona and history) is `sylvia_app::character_chat`.

use futures_util::StreamExt;
use std::sync::{Arc, Mutex, PoisonError};
use sylvia_base::{Json, JsonMap};
use sylvia_provider::error::{ErrorKind, ProviderError, ProviderResult};
use sylvia_provider::retry::{with_retry_notice, RetryReason};
use sylvia_provider::{Provider, ProviderRequest};

/// A character reply in progress, as the chat page sees and controls it: the retry wait it is
/// in, if any, and its Stop.
pub struct ReplyControl {
    waiting: Mutex<Option<RetryReason>>,
    stopped: tokio::sync::watch::Sender<bool>,
}

impl Default for ReplyControl {
    fn default() -> Self {
        Self { waiting: Mutex::new(None), stopped: tokio::sync::watch::channel(false).0 }
    }
}

impl ReplyControl {
    /// Why the reply is waiting to be tried again, while it is.
    pub fn waiting(&self) -> Option<RetryReason> {
        *self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stop the reply: it ends at once, waiting or streaming, and nothing is saved.
    pub fn stop(&self) {
        self.stopped.send_replace(true);
    }
}

/// `collect_reply(provider, messages, request_options=...)`: stream one plain completion and
/// join its visible text; reasoning is never shown. No tools are offered. The reply may take as
/// long as it keeps streaming; a [`SILENCE_SECONDS`](sylvia_provider::types::SILENCE_SECONDS)
/// silence ends it. A reply that fails before its first chunk is tried again under the one retry
/// policy, each wait shown through `control`; a failure after it ends the reply. `control`'s Stop
/// ends it at once with a [`Cancelled`](ErrorKind::Cancelled) error. Dropping the stream closes
/// it, as Python's `aclose`.
pub async fn collect_reply(
    provider: Arc<dyn Provider>,
    messages: Vec<JsonMap>,
    request_options: JsonMap,
    control: &Arc<ReplyControl>,
) -> ProviderResult<String> {
    let request = ProviderRequest {
        messages: messages.into_iter().map(Json::Object).collect(),
        tools: None,
        stream: true,
        timeout: sylvia_provider::types::SILENCE_SECONDS,
        options: request_options,
    };
    let shown = Arc::clone(control);
    let notice =
        Arc::new(move |reason| *shown.waiting.lock().unwrap_or_else(PoisonError::into_inner) = reason);
    let reply = with_retry_notice(notice, async move {
        let mut stream = provider.generate_stream(request);
        let mut reply = String::new();
        while let Some(chunk) = stream.next().await {
            reply.push_str(&chunk?.content);
        }
        Ok(reply)
    });
    let mut stopped = control.stopped.subscribe();
    // A Stop wins over a reply that ends at the same moment: nothing stopped is saved.
    tokio::select! {
        biased;
        _ = stopped.wait_for(|stopped| *stopped) => {
            Err(ProviderError::new(ErrorKind::Cancelled, "The reply was stopped"))
        }
        reply = reply => reply,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use sylvia_provider::error::{ErrorKind, ProviderError};
    use sylvia_provider::types::{ModelInfo, ProviderResponse, ProviderStreamChunk};
    use sylvia_provider::{BoxFuture, ChunkStream};

    /// A provider that records its request and streams scripted chunks.
    struct Scripted {
        chunks: Vec<ProviderResult<ProviderStreamChunk>>,
        seen: Mutex<Option<ProviderRequest>>,
    }

    impl Provider for Scripted {
        fn model_info(&self) -> Option<&ModelInfo> {
            None
        }

        fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
            Box::pin(async { Err(ProviderError::new(ErrorKind::Internal, "not used")) })
        }

        fn generate_stream(&self, request: ProviderRequest) -> ChunkStream<'_> {
            *self.seen.lock().unwrap() = Some(request);
            Box::pin(futures_util::stream::iter(self.chunks.clone()))
        }

        fn close(&self) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    fn chunk(content: &str, reasoning: &str) -> ProviderResult<ProviderStreamChunk> {
        Ok(ProviderStreamChunk {
            content: content.into(),
            reasoning_content: reasoning.into(),
            ..Default::default()
        })
    }

    #[tokio::test]
    async fn joins_the_visible_text_without_tools() {
        let provider = Arc::new(Scripted {
            chunks: vec![chunk("Hel", "thinking"), chunk("", "more"), chunk("lo.", "")],
            seen: Mutex::default(),
        });
        let mut options = JsonMap::new();
        options.insert("max_tokens".into(), 512.into());
        let mut message = JsonMap::new();
        message.insert("role".into(), "user".into());
        message.insert("content".into(), "Hi".into());
        let reply = collect_reply(
            Arc::clone(&provider) as Arc<dyn Provider>,
            vec![message.clone()],
            options.clone(),
            &Arc::default(),
        )
        .await
        .unwrap();
        assert_eq!(reply, "Hello.");
        let seen = provider.seen.lock().unwrap().take().unwrap();
        assert_eq!(seen.messages, vec![Json::Object(message)]);
        assert_eq!(seen.tools, None);
        assert!((seen.timeout - sylvia_provider::types::SILENCE_SECONDS).abs() < f64::EPSILON);
        assert_eq!(seen.options, options);
    }

    #[tokio::test]
    async fn a_stream_failure_ends_the_reply() {
        let failure = ProviderError::new(ErrorKind::Timeout, "slow");
        let provider = Arc::new(Scripted {
            chunks: vec![chunk("Part", ""), Err(failure.clone())],
            seen: Mutex::default(),
        });
        let error = collect_reply(provider as Arc<dyn Provider>, Vec::new(), JsonMap::new(), &Arc::default())
            .await
            .unwrap_err();
        assert_eq!(error.kind, failure.kind);
        assert_eq!(error.message, failure.message);
    }

    /// A provider whose stream first fails `refusals` times before its first chunk, under the
    /// one retry policy, then streams `then` (or nothing, ever, when `then` is empty).
    struct Retried {
        refusals: usize,
        then: Vec<ProviderResult<ProviderStreamChunk>>,
        opened: Arc<Mutex<usize>>,
    }

    impl Provider for Retried {
        fn model_info(&self) -> Option<&ModelInfo> {
            None
        }

        fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
            Box::pin(async { Err(ProviderError::new(ErrorKind::Internal, "not used")) })
        }

        fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
            let opened = Arc::clone(&self.opened);
            sylvia_provider::retry::retry_stream_opening(
                sylvia_provider::types::RetryConfig::default(),
                move || {
                    let attempt = {
                        let mut opened = opened.lock().unwrap();
                        *opened += 1;
                        *opened
                    };
                    if attempt <= self.refusals {
                        let unreachable = ProviderError {
                            unreachable: true,
                            ..ProviderError::connection("unreachable", None)
                        };
                        return Box::pin(futures_util::stream::iter([Err(unreachable)])) as ChunkStream;
                    }
                    if self.then.is_empty() {
                        return Box::pin(futures_util::stream::pending());
                    }
                    Box::pin(futures_util::stream::iter(self.then.clone()))
                },
            )
        }

        fn close(&self) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    fn retried(
        refusals: usize,
        then: Vec<ProviderResult<ProviderStreamChunk>>,
    ) -> (Arc<dyn Provider>, Arc<Mutex<usize>>) {
        let opened = Arc::new(Mutex::new(0));
        (Arc::new(Retried { refusals, then, opened: Arc::clone(&opened) }), opened)
    }

    #[tokio::test(start_paused = true)]
    async fn a_reply_that_cannot_start_is_tried_again_and_the_wait_is_shown() {
        let (provider, opened) = retried(2, vec![chunk("Hello.", "")]);
        let control = Arc::new(ReplyControl::default());
        let reply = collect_reply(provider, Vec::new(), JsonMap::new(), &control).await.unwrap();
        assert_eq!(reply, "Hello.");
        assert_eq!(*opened.lock().unwrap(), 3);
        assert_eq!(control.waiting(), None, "the wait is cleared once the reply starts");
    }

    #[tokio::test]
    async fn stop_during_a_retry_wait_ends_the_reply_at_once() {
        let (provider, opened) = retried(usize::MAX, Vec::new());
        let control = Arc::new(ReplyControl::default());
        let reply = tokio::spawn({
            let control = Arc::clone(&control);
            async move { collect_reply(provider, Vec::new(), JsonMap::new(), &control).await }
        });
        let shown = async {
            while control.waiting().is_none() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(1), shown)
            .await
            .expect("the retry wait is shown");
        assert_eq!(control.waiting(), Some(RetryReason::Unreachable));
        control.stop();
        // The first wait is 2 s or more, so ending within 1 s is ending at Stop.
        let error = tokio::time::timeout(std::time::Duration::from_secs(1), reply)
            .await
            .expect("the reply ends at Stop")
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        assert_eq!(*opened.lock().unwrap(), 1, "nothing is opened after Stop");
    }

    #[tokio::test]
    async fn stop_while_streaming_ends_the_reply() {
        let (provider, _) = retried(0, Vec::new());
        let control = Arc::new(ReplyControl::default());
        control.stop();
        let error = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            collect_reply(provider, Vec::new(), JsonMap::new(), &control),
        )
        .await
        .expect("a stopped reply does not wait for the stream")
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled);
    }
}
