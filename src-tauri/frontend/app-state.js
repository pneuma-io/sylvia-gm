// @ts-check
/* Sylvia GM — the desktop page's shared state (window.SylviaState).
   One object every page script reads and updates: only authoritative projections the owner
   returned, the selected campaign and session, and presentation choices. No secrets, no paths. */
(() => {
  'use strict';
  // ---- Imports ----
  // ---- End of imports ----

  // ---- State: only authoritative projections; no secrets, no paths ----
  const state = {
    bridge: null, // createHostBridge() over SylviaHost.transport(), set by init()
    campaigns: [], // authoritative campaign_index() result
    campaignIndexStatus: 'loading', // loading, ready, or a recoverable projection failure
    campaignIndexError: null,
    campaignIndexRequestId: 0,
    campaignIndexRefresh: null,
    builderChats: [], // durable campaign-independent Builder conversations
    sidebarCollapsed: { left: true, right: false }, // presentation only; the left rail starts thin
    deletingBuilderChats: new Set(),
    archivingItems: new Set(),
    sessionDrafts: new Map(), // unsent compose text isolated by exact session identity
    builderQuestionDrafts: new Map(), // pending question fields isolated by Builder session
    levelUpDrafts: new Map(), // unsent level-up card picks, by session, character and level
    desktopDrafts: null,
    sessionActivities: new Map(), // one stream/retry lifecycle record per exact session identity
    modelChoices: [], // safe owner-projected model metadata
    providerSettings: null, // safe provider metadata; credentials are never projected back
    campaignPartyOptions: null, // party choices for the exact current Ruleset, Setting, and Plan
    campaignPartyOptionsKey: null,
    campaignPartyOptionsStatus: 'idle',
    campaignPartyOptionsGeneration: 0,
    campaignPartyRepair: null,
    constructionRestoreInProgress: false,
    constructionPanelGeneration: 0,
    applicationInfo: null, // host-projected release identity; never campaign truth
    desktopUpdater: null,
    activeCampaignId: null,
    rulesUpdateController: null,
    activeSessionId: null,
    activeSessionRole: null,
    activeSnapshot: null,
    refusedQuestion: null, // the open question whose answer the rules refused, as action/sequence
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
    signedOutAccounts: new Set(), // provider ids of the accounts that last said nobody is signed in
    adminAuditEnabled: false,
    adminAuditTraces: [],
    adminAuditRawTraceCount: 0,
    chatModelMode: 'current',
    sessionReasoning: null, // owner projection, bound to the selected session identity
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
    // The adventures that offer themselves to a new player, and whether the guide asked Home to show them.
    starterPlans: [],
    startersRequested: false,
    pendingImportRepair: null,
    pendingCharacterCard: null,
    pendingLorebook: null,
    characterCardBusy: false,
    hasDerivedCampaignPlan: false,
    activeCreationSubflow: null,
    builderCampaignReturn: null, // the Interview an open Builder chat was started from, and what it saved
    pendingPartyChoice: null, // that saved character, chosen when its party step next lists it
    newCampaignChatStart: null, // a Draft's model, effort and speed, chosen once for New Campaign
    builderLaunchPending: new Set(),
    constructionPanelHome: null,
    constructionPanelNext: null,
    panelProjectionKey: null,
    panelProjectionRequestId: 0,
    panelProjection: null,
    panelOptions: null, // the owner's answer for every control the panels offer, read with them
    panelActionChecks: new Map(),
    foldedActions: new Set(), // the actions folded under "unavailable now" when the panels were last drawn
    // How often the buttons of unchanged panels were checked again; a panel window draws again when it moves.
    panelChecksAgain: 0,
    panelCommitPending: false,
    panelIntentPending: null,
    queueDropNote: null, // what a refused queued step stopped, shown in the queue until the next queue change
    queueNote: null, // what the last Queue press in a panel added, shown in that panel until the queue runs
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
    accountView: 'chatgpt', // which account Settings shows: chatgpt or claude
  };

  // The page's controllers, set once init and wireControls make them: the tutorials, the ready
  // campaign and chat-start dialogs, and the local support report.
  const controllers = {
    tutorials: null,
    readyCampaigns: null,
    chatStart: null,
    localSupportReport: null,
  };

  // How the page's scripts call one another regardless of load order: a script reaches a function
  // defined in a script that loads after it through that script's namespace, when it calls it.
  /**
   * @param {string} namespace
   * @param {string[]} names
   * @returns {Record<string, (...args: any[]) => any>}
   */
  function lateBound(namespace, names) {
    const page = /** @type {any} */ (window);
    return Object.fromEntries(names.map((name) => [name, (...args) => page[namespace][name](...args)]));
  }

  const VALID_THEMES = new Set(['slate', 'sylvia', 'sylvia-dark']);
  const VALID_SETTINGS_TABS = new Set([
    'models',
    'accounts',
    'appearance',
    'dictation',
    'packages',
    'campaign-data',
    'admin',
    'about',
  ]);
  const DISCONNECTED_STREAM_KEY = 'sylvia-gm-disconnected-stream';
  const PANEL_LAYOUT_KEY = 'sylvia-gm-panel-layout-v1';
  const PENDING_PARTY_SELECTION_KEY = 'sylvia-gm-pending-party-selection-v1';

  // ---- Public API ----
  window.SylviaState = {
    DISCONNECTED_STREAM_KEY,
    PANEL_LAYOUT_KEY,
    PENDING_PARTY_SELECTION_KEY,
    VALID_SETTINGS_TABS,
    VALID_THEMES,
    controllers,
    lateBound,
    state,
  };
})();
