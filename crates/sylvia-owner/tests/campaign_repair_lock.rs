//! An open Builder repair locks its campaign against play (`docs/design/campaign-repair.md`
//! section 4): the owner refuses every campaign-changing command for it, named by campaign or by
//! one of its sessions, with one plain reason; reading still works, and other campaigns don't
//! notice. Cancelling the repair through the owner unlocks the campaign.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_repair_sessions::{is_repairing, start_campaign_repair, RepairEntry, REPAIRING};
use sylvia_base::{Json, JsonMap};
use sylvia_owner::dispatch::{dispatch, DispatchContext, Failure};
use sylvia_owner::method::Method;
use sylvia_store::{AuthorityStore, StoreHandle};

fn story_archive() -> Vec<u8> {
    let vectors =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sylvia-store/tests/vectors/archive_validation");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("validation_runs.json")).unwrap())
            .unwrap();
    let mut data = Vec::new();
    GzDecoder::new(std::fs::File::open(vectors.join("archives.bin.gz")).unwrap())
        .read_to_end(&mut data)
        .unwrap();
    let case =
        record["cases"].as_array().unwrap().iter().find(|case| case["name"] == "story_exported").unwrap();
    let (offset, length) =
        (case["offset"].as_u64().unwrap() as usize, case["length"].as_u64().unwrap() as usize);
    data[offset..offset + length].to_vec()
}

fn params(value: Json) -> JsonMap {
    value.as_object().unwrap().clone()
}

/// The refusal's code, or `None` when the owner didn't refuse with one.
async fn refused(context: &DispatchContext, method: Method, request: Json) -> Option<String> {
    match dispatch(context, method, &params(request)).await {
        Err(Failure::Rejected(error)) if error.message == REPAIRING => Some(error.code),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_repair_locks_its_campaign_against_play() {
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join("campaign-repair-lock");
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("story.sylvia-gm-campaign");
    std::fs::write(&source, story_archive()).unwrap();
    let database = root.join("authority.sqlite3");
    let opened = database.clone();
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&opened, None)).unwrap();
    let campaign_id = sylvia_app::authority::portable::recover_campaign(&store, "recovery-story", &source)
        .await
        .unwrap()
        .campaign_id;
    let dm_session: String = rusqlite::Connection::open(&database)
        .unwrap()
        .query_row(
            "SELECT session_id FROM agent_sessions WHERE campaign_id = ? AND role = 'dm'",
            [&campaign_id],
            |row| row.get(0),
        )
        .unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository)));
    let context_bundled = Arc::clone(&bundled);
    let context = DispatchContext::new("owner-repair-lock".into(), root.clone(), store.clone(), bundled);

    let rename = json!({"campaign_id": campaign_id, "display_name": "Renamed"});
    let input = json!({"session_id": dm_session, "text": "I open the door", "operation_id": "op-input"});
    assert_eq!(
        refused(&context, Method::RenameCampaign, rename.clone()).await,
        None,
        "unlocked: no repair refusal"
    );

    start_campaign_repair(
        &store,
        &root,
        &campaign_id,
        RepairEntry::OpenFailed,
        "operation-lock",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    assert_eq!(
        refused(&context, Method::RenameCampaign, rename.clone()).await.as_deref(),
        Some("campaign_repair_open")
    );
    assert_eq!(
        refused(&context, Method::SubmitSessionInput, input).await.as_deref(),
        Some("campaign_repair_open")
    );
    // Reading still works.
    let snapshot = dispatch(&context, Method::Snapshot, &params(json!({"campaign_id": campaign_id}))).await;
    assert!(snapshot.is_ok(), "{snapshot:?}");

    // A copy of the campaign can't be recovered over it: it exists, and can't be purged.
    let recover = json!({"source_path": source, "recovery_id": "recovery-again"});
    match dispatch(&context, Method::RecoverCampaignFile, &params(recover)).await {
        Err(Failure::Rejected(error)) => assert_eq!(error.code, "portable_recovery_campaign_collision"),
        other => panic!("{other:?}"),
    }
    for method in [Method::PurgeCampaign, Method::ArchiveCampaign, Method::ComposeActionSequence] {
        let request = json!({"campaign_id": campaign_id});
        assert_eq!(refused(&context, method, request).await.as_deref(), Some("campaign_repair_open"));
    }

    // An id that isn't plain never reaches a folder, not even one holding a repair record.
    let outside = root.join("x");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::copy(
        root.join("campaign-repairs").join(&campaign_id).join("repair.json"),
        outside.join("repair.json"),
    )
    .unwrap();
    for id in ["../x", "..\\x", "../campaign-repairs/../x"] {
        let named = json!({"campaign_id": id, "display_name": "Renamed"});
        assert_eq!(refused(&context, Method::RenameCampaign, named).await, None, "{id}");
        match dispatch(&context, Method::CancelCampaignRepair, &params(json!({"campaign_id": id}))).await {
            Err(Failure::Rejected(error)) => assert_eq!(error.code, "campaign_repair_id_invalid"),
            other => panic!("{id}: {other:?}"),
        }
        assert!(outside.join("repair.json").is_file(), "{id}");
    }

    // The lock is the repair's file, so a restarted owner keeps it.
    let restarted = DispatchContext::new(
        "owner-repair-lock".into(),
        root.clone(),
        store.clone(),
        Arc::clone(&context_bundled),
    );
    assert_eq!(
        refused(&restarted, Method::RenameCampaign, rename.clone()).await.as_deref(),
        Some("campaign_repair_open")
    );

    let cancelled =
        dispatch(&context, Method::CancelCampaignRepair, &params(json!({"campaign_id": campaign_id})))
            .await
            .unwrap();
    assert_eq!(cancelled["campaign_id"], json!(campaign_id));
    assert!(cancelled["repair"].as_object().is_some(), "{cancelled}");
    assert!(!is_repairing(&root, &campaign_id));
    assert_eq!(refused(&context, Method::RenameCampaign, rename).await, None, "cancelled: unlocked again");
}

/// Why an open repair lets `method` through, or `None` when it refuses it. A new method doesn't
/// compile here until it is placed.
fn let_through(method: Method) -> Option<&'static str> {
    use Method as M;
    Some(match method {
        M::ComposeActionSequence
        | M::ExecuteActionSequence
        | M::ExecutePlayerAction
        | M::ExecutePanelAction
        | M::AppendCampaignSequel
        | M::AdoptCampaignRulesUpdate
        | M::SwitchSessionModel
        | M::SwitchSessionReasoning
        | M::SwitchSessionSpeed
        | M::IngestBuilderSources
        | M::SteerSession
        | M::SubmitSessionInput
        | M::ManualRetrySession
        | M::StartGuidedCampaign
        | M::NavigateGuidedCampaignDraft
        | M::AdvanceGuidedCampaignDraft
        | M::StartGuidedCreationSubflow
        | M::ReturnGuidedCreationSubflow
        | M::BeginCampaignConstruction
        | M::CompleteCampaignConstruction
        | M::FinalizeCampaignConstruction
        | M::StartDmSession
        | M::ExecuteAction
        | M::ResolveMechanicsChoice
        | M::SetMechanicsChoiceAside
        | M::OpenTurn
        | M::CompleteTurn
        | M::StopAgentSession
        | M::ResumeAgentSession
        | M::RenameCampaign
        | M::ArchiveCampaign
        | M::RestoreArchivedCampaign
        | M::TrashCampaign
        | M::RestoreTrashedCampaign
        | M::PurgeCampaign
        | M::AdoptProposedCharacters => return None,
        M::HandshakeStatus
        | M::CampaignIndex
        | M::CampaignCreationCatalog
        | M::ReadyCampaignCatalog
        | M::SavedLorebook
        | M::BuilderChatIndex
        | M::Snapshot
        | M::DisplaySnapshot
        | M::PlayerProjection
        | M::PlayerProjectionPage
        | M::PlayerProjectionUpdate
        | M::CampaignPanels
        | M::CampaignPortraits
        | M::PortraitImage
        | M::DisplayChanges
        | M::ActionSequence
        | M::PlayerOptions
        | M::PlayerActionAvailability
        | M::PreviewPlayerAction
        | M::PanelActionReceipt
        | M::PreviewPanelAction
        | M::CampaignSequelContext
        | M::PreviewCampaignSequel
        | M::PackageCandidates
        | M::CampaignRulesUpdateOptions
        | M::PreviewCampaignRulesUpdate
        | M::InspectPackageCandidate
        | M::PackageCandidateText
        | M::ComparePackageCandidates
        | M::CampaignPartyOptions
        | M::ModelChoices
        | M::ProviderSettings
        | M::AdminFullAuditStatus
        | M::AdminFullAuditRecord
        | M::ExportAdminFullAudit
        | M::DetectLocalProviders
        | M::DiscoverProviderModels
        | M::ValidateProviderModel
        | M::InspectProviderThinking
        | M::SessionContext
        | M::SessionHistoryPage
        | M::RetryableInterruption
        | M::NarrationAttemptStatus
        | M::ProviderStreamStatus
        | M::PreviewCharacterCardFile
        | M::GuidedCampaignContribution
        | M::Catalog
        | M::BackupDatabase
        | M::ExportCampaignPlanFile
        | M::ExportPackageCandidate
        | M::ExportPackageCandidateFile
        | M::ExportCampaign
        | M::ExportCampaignFile
        | M::OnePromptBuildStatus
        | M::LoadDesktopDrafts
        | M::PreviewLocalReport
        | M::ProblemReport => "reads",
        M::InterruptStream
        | M::InterruptProviderStream
        | M::DisconnectStream
        | M::DisconnectProviderStream
        | M::StreamHeartbeat
        | M::ProviderStreamHeartbeat
        | M::ReconnectStream
        | M::ReconnectProviderStream => "about a running reply, and none runs while a repair is open",
        M::StartCampaignRepair | M::CancelCampaignRepair => "the repair's own",
        M::RecoverCampaign | M::RecoverCampaignFile => {
            "refuses a campaign that exists, and one being repaired can't be purged"
        }
        M::CustomizeReadyCampaign
        | M::StartReadyCampaign
        | M::CreateGuidedCampaignDraft
        | M::ConfirmNewCampaign => "starts a new campaign",
        M::CharacterChat
        | M::SendCharacterChatMessage
        | M::StartImportRepair
        | M::CreateBuilderChat
        | M::RenameBuilderChat
        | M::DeleteBuilderChat
        | M::ArchiveBuilderChat
        | M::RestoreBuilderChat => "a chat of no campaign",
        M::DeleteReusableLibraryEntry
        | M::SaveReusableCampaignPlan
        | M::InstallPackage
        | M::InstallPackageFile
        | M::ConfirmCharacterCardImport => "changes the library, not a campaign",
        M::OpenProviderSetup
        | M::ChatgptConnection
        | M::ClaudeConnection
        | M::SetAdminFullAudit
        | M::SaveProviderSettings
        | M::RemoveProviderSettings
        | M::SetDefaultModel
        | M::SetChatDefaults
        | M::SaveDesktopDrafts
        | M::RecordLocalFault
        | M::SaveLocalReport
        | M::OpenIssuePage
        | M::CancelLocalReport
        | M::CancelDisplayLoad
        | M::Renderer
        | M::Shutdown
        | M::DesktopUpdateConfirmStartup
        | M::DesktopUpdateState
        | M::DesktopUpdateCheck
        | M::DesktopUpdateDownload
        | M::DesktopUpdateCancel
        | M::DesktopUpdateDefer
        | M::DesktopUpdatePrepare
        | M::DesktopUpdateHandoff
        | M::DesktopUpdateReserve
        | M::DesktopUpdateAbort
        | M::DesktopUpdateShutdown => "changes the app's settings, drafts, reports or updates",
    })
}

#[test]
fn every_command_is_locked_or_says_why_not() {
    for method in Method::ALL {
        assert_eq!(
            method.writes(),
            let_through(*method).is_none(),
            "{}: `writes` in method.rs",
            method.name()
        );
    }
}
