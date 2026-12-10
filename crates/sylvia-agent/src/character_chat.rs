//! `application/character_chat.py`'s `collect_reply`: the one provider call of a character
//! chat. The chat itself (its files, persona and history) is `sylvia_app::character_chat`.

use futures_util::StreamExt;
use std::sync::Arc;
use sylvia_base::{Json, JsonMap};
use sylvia_provider::error::ProviderResult;
use sylvia_provider::{Provider, ProviderRequest};

/// `collect_reply(provider, messages, request_options=...)`: stream one plain completion and
/// join its visible text; reasoning is never shown. No tools are offered. The reply may take as
/// long as it keeps streaming; a [`SILENCE_SECONDS`](sylvia_provider::types::SILENCE_SECONDS)
/// silence ends it. A failure the stream reports ends the reply with it, even before its first
/// chunk: the chat can neither show a retry wait nor stop one, so its stream is not retried, and
/// the page keeps the message to send again. Dropping the stream closes it, as Python's `aclose`.
pub async fn collect_reply(
    provider: Arc<dyn Provider>,
    messages: Vec<JsonMap>,
    request_options: JsonMap,
) -> ProviderResult<String> {
    let request = ProviderRequest {
        messages: messages.into_iter().map(Json::Object).collect(),
        tools: None,
        stream: true,
        timeout: sylvia_provider::types::SILENCE_SECONDS,
        options: request_options,
    };
    sylvia_provider::retry::without_stream_retry(async move {
        let mut stream = provider.generate_stream(request);
        let mut reply = String::new();
        while let Some(chunk) = stream.next().await {
            reply.push_str(&chunk?.content);
        }
        Ok(reply)
    })
    .await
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
        let reply =
            collect_reply(Arc::clone(&provider) as Arc<dyn Provider>, vec![message.clone()], options.clone())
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
        let error =
            collect_reply(provider as Arc<dyn Provider>, Vec::new(), JsonMap::new()).await.unwrap_err();
        assert_eq!(error.kind, failure.kind);
        assert_eq!(error.message, failure.message);
    }
}
