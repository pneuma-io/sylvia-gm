//! The owner's command table.
//!
//! Written once from `interfaces/commands/registry.py` at snapshot `0da1010feb5a520f917f5d69ff8553ddb174e9e7` by
//! `docs/rust-port/tools/port_ledger.py`, and maintained by hand since. When a command is
//! ported, add its handler in `commands/<topic>.rs`, change its status here to `Ported` and
//! tick it in `docs/rust-port/commands.md`.

/// Whether the Rust owner answers a command itself yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Still answered only by the Python owner.
    Pending,
    /// Answered by the Rust owner and covered by a comparison session.
    Ported,
}

/// One owner command.
#[derive(Debug, Clone, Copy)]
pub struct Command {
    /// The `method` of the request.
    pub name: &'static str,
    /// Python handler module under `interfaces/commands`, empty for run-loop methods.
    pub topic: &'static str,
    /// May be called through the WebUI host.
    pub webui: bool,
    /// Recorded by local diagnostics.
    pub diagnostics: bool,
    /// Port status.
    pub status: Status,
}

const fn ported(name: &'static str, topic: &'static str, webui: bool, diagnostics: bool) -> Command {
    Command { name, topic, webui, diagnostics, status: Status::Ported }
}

/// Every command in `COMMAND_REGISTRY`, in Python's declaration order.
pub const REGISTRY: &[Command] = &[
    ported("handshake_status", "campaigns", false, true),
    ported("campaign_index", "campaigns", true, true),
    ported("campaign_creation_catalog", "campaigns", true, true),
    ported("ready_campaign_catalog", "campaigns", true, false),
    ported("customize_ready_campaign", "campaigns", true, false),
    ported("start_ready_campaign", "campaigns", true, false),
    ported("delete_reusable_library_entry", "campaigns", true, true),
    ported("character_chat", "character_chat", true, true),
    ported("send_character_chat_message", "character_chat", true, true),
    ported("builder_chat_index", "builder", true, true),
    ported("start_import_repair", "builder", true, true),
    ported("create_builder_chat", "builder", true, true),
    ported("rename_builder_chat", "builder", true, true),
    ported("delete_builder_chat", "builder", true, true),
    ported("archive_builder_chat", "builder", true, true),
    ported("restore_builder_chat", "builder", true, true),
    ported("snapshot", "campaigns", false, true),
    ported("display_snapshot", "campaigns", true, true),
    ported("player_projection", "campaigns", true, true),
    ported("player_projection_page", "campaigns", true, true),
    ported("campaign_panels", "actions", true, true),
    ported("action_sequence", "actions", true, true),
    ported("compose_action_sequence", "actions", true, true),
    ported("execute_action_sequence", "actions", true, true),
    ported("player_action_availability", "actions", true, true),
    ported("execute_player_action", "actions", true, true),
    ported("preview_player_action", "actions", true, true),
    ported("execute_panel_action", "actions", true, true),
    ported("panel_action_receipt", "actions", true, true),
    ported("preview_panel_action", "actions", true, true),
    ported("append_campaign_sequel", "campaigns", true, true),
    ported("campaign_sequel_context", "campaigns", true, true),
    ported("preview_campaign_sequel", "campaigns", true, true),
    ported("package_candidates", "packages", true, true),
    ported("campaign_rules_update_options", "campaigns", true, false),
    ported("preview_campaign_rules_update", "campaigns", true, false),
    ported("adopt_campaign_rules_update", "campaigns", true, false),
    ported("inspect_package_candidate", "packages", true, true),
    ported("package_candidate_text", "packages", true, true),
    ported("compare_package_candidates", "packages", true, true),
    ported("campaign_party_options", "campaigns", true, true),
    ported("model_choices", "providers", true, true),
    ported("provider_settings", "providers", true, true),
    ported("open_provider_setup", "providers", true, true),
    ported("chatgpt_connection", "providers", false, true),
    ported("claude_connection", "providers", false, true),
    ported("admin_full_audit_status", "providers", true, true),
    ported("admin_full_audit_record", "providers", true, true),
    ported("export_admin_full_audit", "providers", false, true),
    ported("set_admin_full_audit", "providers", true, true),
    ported("detect_local_providers", "providers", true, true),
    ported("discover_provider_models", "providers", true, true),
    ported("validate_provider_model", "providers", true, true),
    ported("save_provider_settings", "providers", true, true),
    ported("remove_provider_settings", "providers", true, true),
    ported("set_default_model", "providers", true, true),
    ported("set_chat_defaults", "providers", true, true),
    ported("switch_session_model", "providers", true, true),
    ported("switch_session_reasoning", "sessions", true, true),
    ported("switch_session_speed", "sessions", true, true),
    ported("inspect_provider_thinking", "providers", true, true),
    ported("session_context", "sessions", true, true),
    ported("session_history_page", "sessions", true, true),
    ported("ingest_builder_sources", "builder", false, true),
    ported("steer_session", "sessions", true, true),
    ported("submit_session_input", "sessions", true, true),
    ported("interrupt_stream", "sessions", true, true),
    ported("interrupt_provider_stream", "providers", true, true),
    ported("retryable_interruption", "campaigns", true, true),
    ported("manual_retry_session", "sessions", true, true),
    ported("disconnect_stream", "sessions", true, true),
    ported("disconnect_provider_stream", "providers", true, true),
    ported("stream_heartbeat", "sessions", true, true),
    ported("provider_stream_heartbeat", "providers", true, true),
    ported("narration_attempt_status", "sessions", true, true),
    ported("provider_stream_status", "providers", true, true),
    ported("reconnect_stream", "sessions", true, true),
    ported("reconnect_provider_stream", "providers", true, true),
    ported("install_package", "packages", false, true),
    ported("confirm_character_card_import", "packages", true, true),
    ported("preview_character_card_file", "packages", false, true),
    ported("install_package_file", "packages", false, true),
    ported("start_guided_campaign", "campaigns", true, true),
    ported("create_guided_campaign_draft", "campaigns", true, true),
    ported("navigate_guided_campaign_draft", "campaigns", true, true),
    ported("advance_guided_campaign_draft", "campaigns", true, true),
    ported("guided_campaign_contribution", "campaigns", true, true),
    ported("save_reusable_campaign_plan", "campaigns", true, true),
    ported("start_guided_creation_subflow", "campaigns", true, true),
    ported("return_guided_creation_subflow", "campaigns", true, true),
    ported("confirm_new_campaign", "campaigns", true, true),
    ported("begin_campaign_construction", "campaigns", true, true),
    ported("complete_campaign_construction", "campaigns", false, true),
    ported("finalize_campaign_construction", "campaigns", true, true),
    ported("start_dm_session", "sessions", true, true),
    ported("catalog", "campaigns", true, true),
    ported("execute_action", "actions", false, true),
    ported("resolve_mechanics_choice", "actions", true, true),
    ported("open_turn", "actions", false, true),
    ported("complete_turn", "actions", false, true),
    ported("stop_agent_session", "sessions", true, true),
    ported("resume_agent_session", "sessions", true, true),
    ported("rename_campaign", "campaigns", true, true),
    ported("archive_campaign", "campaigns", true, true),
    ported("restore_archived_campaign", "campaigns", true, true),
    ported("trash_campaign", "campaigns", true, true),
    ported("restore_trashed_campaign", "campaigns", true, true),
    ported("purge_campaign", "campaigns", true, true),
    ported("backup_database", "campaigns", false, true),
    ported("export_campaign_plan_file", "campaigns", false, true),
    ported("export_package_candidate", "packages", false, true),
    ported("export_package_candidate_file", "packages", false, true),
    ported("export_campaign", "campaigns", false, true),
    ported("export_campaign_file", "campaigns", false, true),
    ported("recover_campaign", "campaigns", false, true),
    ported("recover_campaign_file", "campaigns", false, true),
    ported("cancel_display_load", "", true, false),
    ported("cancel_local_report", "", false, true),
    ported("load_desktop_drafts", "", true, false),
    ported("preview_local_report", "", false, true),
    ported("record_local_fault", "", true, true),
    ported("renderer", "", false, true),
    ported("save_desktop_drafts", "", true, false),
    ported("save_local_report", "", false, true),
    // One-prompt No Ruleset campaigns (#722): added after the port.
    ported("one_prompt_build_status", "campaigns", true, false),
    ported("adopt_proposed_characters", "campaigns", true, true),
];

/// Methods `owner_process.run` answers itself before consulting the registry.
pub const RUN_LOOP_METHODS: &[&str] = &[
    "shutdown",
    "desktop_update_confirm_startup",
    "desktop_update_state",
    "desktop_update_check",
    "desktop_update_download",
    "desktop_update_cancel",
    "desktop_update_defer",
    "desktop_update_prepare",
    "desktop_update_handoff",
    "desktop_update_reserve",
    "desktop_update_abort",
    "desktop_update_shutdown",
];

/// Look a registry command up by name.
pub fn find(name: &str) -> Option<&'static Command> {
    REGISTRY.iter().find(|command| command.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_the_snapshot_registry() {
        assert_eq!(REGISTRY.len(), 126);
        let mut names: Vec<&str> = REGISTRY.iter().map(|command| command.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 126, "command names are unique");
        assert_eq!(REGISTRY.iter().filter(|c| c.webui).count(), 101);
        assert_eq!(REGISTRY.iter().filter(|c| c.diagnostics).count(), 116);
    }

    /// Every command is ported, so dispatch's `rust_port_pending` answer (kept for a command
    /// Python adds before the Rust owner does) is unreachable from this table.
    #[test]
    fn no_command_is_pending() {
        let pending: Vec<&str> =
            REGISTRY.iter().filter(|c| c.status == Status::Pending).map(|c| c.name).collect();
        assert!(pending.is_empty(), "still pending: {pending:?}");
    }
}
