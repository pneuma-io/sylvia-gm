// @ts-check
/* Sylvia GM — the desktop page's shared state (window.SylviaState).
   One object every page script reads and updates: only authoritative projections the owner
   returned, the selected campaign and session, and presentation choices. No secrets, no paths. */
(() => {
  'use strict';

  // ---- State: only authoritative projections; no secrets, no paths ----
  const state = {
    bridge: null,            // createHostBridge() over SylviaHost.transport(), set by init()
    campaigns: [],           // authoritative campaign_index() result
    campaignIndexStatus: 'loading', // loading, ready, or a recoverable projection failure
    campaignIndexError: null,
    campaignIndexRequestId: 0,
    campaignIndexRefresh: null,
    builderChats: [],        // durable campaign-independent Builder conversations
    sidebarCollapsed: { left: true, right: false }, // presentation only; the left rail starts thin
    deletingBuilderChats: new Set(),
    archivingItems: new Set(),
    sessionDrafts: new Map(), // unsent compose text isolated by exact session identity
    builderQuestionDrafts: new Map(), // pending question fields isolated by Builder session
    desktopDrafts: null,
    sessionActivities: new Map(), // one stream/retry lifecycle record per exact session identity
    modelChoices: [],         // safe owner-projected model metadata
    providerSettings: null,   // safe provider metadata; credentials are never projected back
    campaignPartyOptions: null, // party choices for the exact current Ruleset, Setting, and Plan
    campaignPartyOptionsKey: null,
    campaignPartyOptionsStatus: 'idle',
    campaignPartyOptionsGeneration: 0,
    campaignPartyRepair: null,
    constructionRestoreInProgress: false,
    constructionPanelGeneration: 0,
    applicationInfo: null,    // host-projected release identity; never campaign truth
    desktopUpdater: null,
    activeCampaignId: null,
    rulesUpdateController: null,
    activeSessionId: null,
    activeSessionRole: null,
    activeSnapshot: null,
    campaignOpening: null, // selected display work only; never owns a running model turn
    displayHistory: null, // only the selected session's loaded display pages
    selectedTheme: 'slate',
    pendingModelMode: null,
    providerDiscovery: { offset: 0, total: 0, hasMore: false, models: [] },
    providerCapacity: null,
    providerModelMetadata: null,
    modelEditor: { route: 'api', providerId: null, modelId: null, step: 'connection' },
    savedModelNotice: null,
    pendingChatGPTModelId: null,
    pendingClaudeModel: null,
    adminAuditEnabled: false,
    adminAuditTraces: [],
    adminAuditRawTraceCount: 0,
    chatModelMode: 'current',
    sessionReasoning: null,  // owner projection, bound to the selected session identity
    reasoningPending: null,
    constructionStep: 0,
    constructionDraftId: null,
    constructionRevision: 0,
    constructionAnswers: {},
    constructionContributions: {},
    constructionNameSuggested: true,
    campaignCreationCatalog: [],
    rulesetCandidates: [],
    rulesetInspection: null,
    rulesetPackageIndex: 0,
    reusableCampaignPlans: [],
    pendingImportRepair: null,
    pendingCharacterCard: null,
    characterCardBusy: false,
    hasDerivedCampaignPlan: false,
    activeCreationSubflow: null,
    builderLaunchPending: new Set(),
    constructionPanelHome: null,
    constructionPanelNext: null,
    panelProjectionKey: null,
    panelProjectionRequestId: 0,
    panelProjection: null,
    panelActionChecks: new Map(),
    panelCommitPending: false,
    panelIntentPending: null,
    panelRecoveryAbsent: null,
    panelTabs: {},
    tacticalSelections: {},
    tacticalViews: {},
    tacticalFocusCells: {}, // last keyboard cell per campaign/session/map; outlives panel resets
    networkSelections: {},
    crossSurfaceFocus: null,
    characterInspection: null,
    view: 'home',
    controlsWired: false,
    navigationRefreshBusy: false,
    campaignConfirmationPending: false,
    campaignHandoffPending: false,
    sequelDialog: null,
  };

  // ---- Public API ----
  window.SylviaState = { state };
})();
