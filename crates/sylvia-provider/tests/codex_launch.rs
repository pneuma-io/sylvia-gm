//! The Codex App Server's launch arguments.

use sylvia_provider::chatgpt::process::{codex_cuts, APP_SERVER_ARGUMENTS, TOOL_OUTPUT_TOKEN_LIMIT};
use sylvia_provider::claude::transcript::MAX_RESULT_SIZE_CHARS;

#[test]
fn tool_results_get_the_claude_ceiling() {
    let overrides: Vec<&str> =
        APP_SERVER_ARGUMENTS.windows(2).filter(|pair| pair[0] == "-c").map(|pair| pair[1]).collect();
    assert!(overrides.iter().all(|value| value.contains('=')), "every -c is followed by key=value");
    let limit: Vec<&str> =
        overrides.iter().filter_map(|value| value.strip_prefix("tool_output_token_limit=")).collect();
    assert_eq!(limit, [TOOL_OUTPUT_TOKEN_LIMIT.to_string()]);
    assert_eq!(TOOL_OUTPUT_TOKEN_LIMIT * 4, MAX_RESULT_SIZE_CHARS);
    // Codex keeps 150,000 tokens of a result: 600,000 bytes.
    assert!(!codex_cuts(600_000));
    assert!(codex_cuts(600_001));
}
