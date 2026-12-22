//! How a rule states a finding.

use super::PACKAGE_RECORD_PATH;
use sylvia_domain::error::RulesetDiagnostic;

/// A finding about `file`.
pub(super) fn finding(
    code: &str,
    package_id: &str,
    file: &str,
    path: Option<String>,
    message: String,
    guidance: &str,
) -> RulesetDiagnostic {
    RulesetDiagnostic {
        code: code.into(),
        phase: if file == PACKAGE_RECORD_PATH { "package_record" } else { "runtime" }.into(),
        message,
        file: Some(file.into()),
        path,
        package_id: Some(package_id.into()),
        guidance: Some(guidance.into()),
        ..Default::default()
    }
}
