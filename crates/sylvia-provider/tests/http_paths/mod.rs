//! One provider for each way Sylvia sends a request over HTTP, on a scripted transport.

use std::sync::Arc;
use sylvia_provider::anthropic::{AnthropicEnvironment, AnthropicProvider};
use sylvia_provider::gemini::GeminiProvider;
use sylvia_provider::http::ScriptedTransport;
use sylvia_provider::openai_compat::{OpenAICompatProvider, SdkEnvironment};
use sylvia_provider::types::ModelInfo;
use sylvia_provider::Provider;

const URL: &str = "https://models.example.test/v1";
const KEY: &str = "test-key-not-a-secret";
pub const PATHS: [&str; 4] =
    ["chat_completions", "responses", "anthropic_messages", "gemini_generate_content"];

/// The provider of this path on `transport`.
pub fn provider(path: &str, transport: &ScriptedTransport) -> Box<dyn Provider> {
    let mut info = ModelInfo::new("test/model", "Model", "Test Provider", "custom", "byok");
    info.transport = path.into();
    let (info, transport) = (info.post_init(), Arc::new(transport.clone()));
    match path {
        "anthropic_messages" => Box::new(
            AnthropicProvider::new(
                URL,
                KEY,
                info,
                None,
                None,
                4096,
                Vec::new(),
                AnthropicEnvironment::default(),
                transport,
            )
            .expect("provider builds"),
        ),
        "gemini_generate_content" => Box::new(GeminiProvider::new(URL, KEY, info, Vec::new(), transport)),
        _ => Box::new(
            OpenAICompatProvider::new(
                URL,
                Some(KEY),
                Some(info),
                None,
                None,
                Vec::new(),
                SdkEnvironment::default(),
                transport,
            )
            .expect("provider builds"),
        ),
    }
}
