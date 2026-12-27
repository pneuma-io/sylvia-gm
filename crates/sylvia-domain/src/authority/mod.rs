//! Ruleset-neutral campaign authority contracts.
//!
//! The types with validation keep their fields private and are built through `new`, which runs
//! the checks in a fixed order and fails with the first message, so an invalid value cannot
//! exist. Plain records without validation keep public fields.
//!
//! A [`Json`] is owned, changed only through `&mut`, and holds only finite numbers and string
//! keys, so [`owned_payload`] has only one check left that can fail.

use crate::error::{DomainError, DomainResult};
use std::collections::HashSet;
use sylvia_base::{text, Json, JsonMap};

mod records;
pub use records::*;

/// A text enum: `as_str` is the value, `parse` reads one back.
macro_rules! str_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $value:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
        }

        impl $name {
            /// Every member in declaration order.
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            /// The member's value, as `member.value` gives it.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $value,)+
                }
            }

            /// The member with this value, or `None`.
            pub fn parse(value: &str) -> Option<Self> {
                match value {
                    $($value => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }
    };
}
pub(crate) use str_enum;

/// Checks an authority identity already known to be text.
///
/// Whitespace is `sylvia_base::text::strip`'s set, and the SHA-256 length counts code points.
pub fn validate_authority_identity<'a>(value: &'a str, label: &str, sha256: bool) -> DomainResult<&'a str> {
    let stripped = text::strip(value);
    if stripped.is_empty() {
        return Err(DomainError::value(format!("{label} must be a non-whitespace string")));
    }
    if value != stripped {
        return Err(DomainError::value(format!("{label} must not have leading or trailing whitespace")));
    }
    if sha256 && (text::len(value) != 64 || value.chars().any(|c| !"0123456789abcdef".contains(c))) {
        return Err(DomainError::value(format!("{label} must be 64 lowercase hexadecimal characters")));
    }
    Ok(value)
}

/// `validate_authority_identity(value, ...)` for any JSON value: a non-string fails like blank text.
pub fn validate_authority_identity_value<'a>(
    value: &'a Json,
    label: &str,
    sha256: bool,
) -> DomainResult<&'a str> {
    match value {
        Json::String(text) => validate_authority_identity(text, label, sha256),
        _ => Err(DomainError::value(format!("{label} must be a non-whitespace string"))),
    }
}

/// `owned_payload(value)`: an owned JSON object, rejecting every other top-level shape.
pub fn owned_payload(value: &Json) -> DomainResult<JsonMap> {
    match value {
        Json::Object(map) => Ok(map.clone()),
        _ => Err(DomainError::type_error("Safe payload must be a JSON object")),
    }
}

str_enum! {
    /// F1 lifecycle states that affect command admission.
    LifecycleState {
        Active = "active",
        Archived = "archived",
        Tombstoned = "tombstoned",
    }
}

str_enum! {
    /// The sole campaign-changing role.
    WriterRole {
        Builder = "builder",
        Dm = "dm",
        None = "none",
    }
}

str_enum! {
    /// Whether one participant has exact package/schema proof or is quarantined.
    ParticipantValidationStatus {
        Validated = "validated",
        Quarantined = "quarantined",
    }
}

pub fn lifecycle_writer_is_legal(lifecycle: LifecycleState, writer: WriterRole) -> bool {
    if lifecycle == LifecycleState::Active {
        return matches!(writer, WriterRole::Builder | WriterRole::Dm);
    }
    writer == WriterRole::None
}

str_enum! {
    /// Exact lock membership role.
    PackageRole {
        Primary = "primary",
        Dependency = "dependency",
    }
}

str_enum! {
    /// F1-sized durable TURN lifecycle.
    TurnStatus {
        Open = "open",
        Completed = "completed",
    }
}

str_enum! {
    /// Terminal F1 action outcomes.
    ActionStatus {
        Committed = "committed",
        Failed = "failed",
    }
}

str_enum! {
    /// Chronological records in the sole campaign event sequence.
    CanonicalEventType {
        Think = "think",
        Talk = "talk",
        ActionDeclared = "action_declared",
        ToolCall = "tool_call",
        ToolResult = "tool_result",
        StateMutation = "state_mutation",
        Consequence = "consequence",
        ActionCommitted = "action_committed",
        ActionFailed = "action_failed",
    }
}

str_enum! {
    /// Safe canonical visibility; private provider output has no canonical value.
    EventVisibility {
        InternalSafe = "internal_safe",
        PlayerSafe = "player_safe",
    }
}

str_enum! {
    /// The only prose channels admitted to canonical campaign chronology.
    ProseChannel {
        SafeThink = "safe_think",
        Talk = "talk",
    }
}

str_enum! {
    /// Ruleset-authored guidance for how the GM treats one available mechanic.
    ModelToolBehavior {
        Optional = "optional",
        RequiredEngineTransition = "required_engine_transition",
        /// Requires a Ruleset choice; never execute it with guessed or empty inputs.
        RequiredRulesetDecision = "required_ruleset_decision",
        LeavesPlayerIntentPending = "leaves_player_intent_pending",
        ResolvesPlayerIntent = "resolves_player_intent",
        SupportsPlayerIntent = "supports_player_intent",
    }
}

str_enum! {
    /// Who supplies the next genuine gameplay decision.
    ModelDecisionOwner {
        Player = "player",
        Gm = "gm",
    }
}

str_enum! {
    /// Trace sink identities used by deny-by-default ingress admission.
    InspectorTraceSink {
        Inspector = "inspector",
        Logger = "logger",
        Canonical = "canonical",
        Export = "export",
    }
}

str_enum! {
    /// Ruleset-neutral player projection item kinds.
    PlayerProjectionKind {
        Think = "think",
        Talk = "talk",
        PendingTool = "pending_tool",
        MechanicsChoice = "mechanics_choice",
        ToolCard = "tool_card",
        Retry = "retry",
        /// What a finished reply told that the game hasn't saved yet.
        UnsavedRecords = "unsaved_records",
    }
}

/// One exact dependency link inside a lock entry (`PackageDependency`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PackageDependency {
    package_id: String,
    version: String,
    sha256: String,
    kind: String,
    namespace: String,
}

impl PackageDependency {
    /// The namespace when none is given.
    pub const LEGACY_NAMESPACE: &'static str = "legacy";

    pub fn new(
        package_id: impl Into<String>,
        version: impl Into<String>,
        sha256: impl Into<String>,
        kind: impl Into<String>,
        namespace: impl Into<String>,
    ) -> DomainResult<Self> {
        let value = Self {
            package_id: package_id.into(),
            version: version.into(),
            sha256: sha256.into(),
            kind: kind.into(),
            namespace: namespace.into(),
        };
        validate_authority_identity(&value.package_id, "Dependency package identity", false)?;
        validate_authority_identity(&value.version, "Dependency version", false)?;
        validate_authority_identity(&value.sha256, "Dependency SHA-256", true)?;
        validate_authority_identity(&value.kind, "Dependency kind", false)?;
        validate_authority_identity(&value.namespace, "Dependency namespace", false)?;
        Ok(value)
    }

    pub fn package_id(&self) -> &str {
        &self.package_id
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    pub fn kind(&self) -> &str {
        &self.kind
    }
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// `(package_id, version, sha256)`, the exact identity the dependency names.
    pub fn identity(&self) -> (&str, &str, &str) {
        (&self.package_id, &self.version, &self.sha256)
    }
}

/// One exact member of a campaign package lock (`PackageLockEntry`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PackageLockEntry {
    package_id: String,
    version: String,
    sha256: String,
    role: PackageRole,
    load_order: i64,
    dependencies: Vec<PackageDependency>,
    capabilities: Vec<String>,
}

impl PackageLockEntry {
    /// Checks the fields in a fixed order and fails with the first error.
    pub fn new(
        package_id: impl Into<String>,
        version: impl Into<String>,
        sha256: impl Into<String>,
        role: PackageRole,
        load_order: i64,
        dependencies: Vec<PackageDependency>,
        capabilities: Vec<String>,
    ) -> DomainResult<Self> {
        let value = Self {
            package_id: package_id.into(),
            version: version.into(),
            sha256: sha256.into(),
            role,
            load_order,
            dependencies,
            capabilities,
        };
        validate_authority_identity(&value.package_id, "Package identity", false)?;
        validate_authority_identity(&value.version, "Package version", false)?;
        validate_authority_identity(&value.sha256, "Package SHA-256", true)?;
        for capability in &value.capabilities {
            validate_authority_identity(capability, "Package capability", false)?;
        }
        if value.load_order < 0 {
            return Err(DomainError::value("Package load order cannot be negative"));
        }
        if !all_unique(value.capabilities.iter()) {
            return Err(DomainError::value("Package capabilities must be unique"));
        }
        if !all_unique(value.dependencies.iter().map(|dependency| &dependency.package_id)) {
            return Err(DomainError::value("A package cannot repeat logical dependency membership"));
        }
        Ok(value)
    }

    pub fn package_id(&self) -> &str {
        &self.package_id
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    pub fn role(&self) -> PackageRole {
        self.role
    }
    pub fn load_order(&self) -> i64 {
        self.load_order
    }
    pub fn dependencies(&self) -> &[PackageDependency] {
        &self.dependencies
    }
    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    /// The entry's identity: id, version and SHA-256.
    pub fn identity(&self) -> (&str, &str, &str) {
        (&self.package_id, &self.version, &self.sha256)
    }
}

/// The exact package closure a campaign runs with (`PackageLock`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct PackageLock {
    entries: Vec<PackageLockEntry>,
}

impl PackageLock {
    /// Checks the entries in a fixed order and fails with the first error.
    pub fn new(entries: Vec<PackageLockEntry>) -> DomainResult<Self> {
        if !entries.is_empty()
            && entries.iter().filter(|entry| entry.role == PackageRole::Primary).count() != 1
        {
            return Err(DomainError::value(
                "A nonempty campaign package lock requires exactly one primary package",
            ));
        }
        if !all_unique(entries.iter().map(|entry| &entry.package_id)) {
            return Err(DomainError::value("A logical package may have only one exact identity in a lock"));
        }
        let orders: Vec<i64> = entries.iter().map(|entry| entry.load_order).collect();
        if !all_unique(orders.iter()) {
            return Err(DomainError::value("Package load order must be unique"));
        }
        if orders.windows(2).any(|pair| pair[0] > pair[1]) {
            return Err(DomainError::value("Package entries must use canonical load order"));
        }
        let identities: HashSet<(&str, &str, &str)> =
            entries.iter().map(PackageLockEntry::identity).collect();
        for entry in &entries {
            for dependency in &entry.dependencies {
                if !identities.contains(&dependency.identity()) {
                    return Err(DomainError::value(
                        "Every exact dependency must be present in the lock closure",
                    ));
                }
            }
        }
        Ok(Self { entries })
    }

    /// The empty lock, `PackageLock(entries=())`.
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[PackageLockEntry] {
        &self.entries
    }

    /// The single primary entry of a nonempty lock.
    pub fn primary(&self) -> Option<&PackageLockEntry> {
        self.entries.iter().find(|entry| entry.role == PackageRole::Primary)
    }
}

fn all_unique<T: Eq + std::hash::Hash>(items: impl Iterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    items.into_iter().all(|item| seen.insert(item))
}

/// The fields of a [`Participant`], before validation.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticipantFields {
    pub participant_id: String,
    pub kind: String,
    pub package_id: String,
    pub package_version: String,
    pub data: JsonMap,
    pub package_sha256: Option<String>,
    pub schema_id: Option<String>,
    pub schema_sha256: Option<String>,
    /// Text, because it is converted and checked in the middle of the other checks. Defaults to
    /// `"quarantined"`.
    pub validation_status: String,
    pub adaptation_id: Option<String>,
}

/// One campaign participant artifact (`Participant`, also `ParticipantArtifact`).
#[derive(Debug, Clone, PartialEq)]
pub struct Participant {
    fields: ParticipantFields,
    status: ParticipantValidationStatus,
}

/// The same type under its artifact name.
pub type ParticipantArtifact = Participant;

impl Participant {
    /// Checks the fields in a fixed order and fails with the first error.
    pub fn new(fields: ParticipantFields) -> DomainResult<Self> {
        validate_authority_identity(&fields.participant_id, "Participant identity", false)?;
        validate_authority_identity(&fields.kind, "Participant kind", false)?;
        validate_authority_identity(&fields.package_id, "Participant package identity", false)?;
        validate_authority_identity(&fields.package_version, "Participant package version", false)?;
        let status = ParticipantValidationStatus::parse(&fields.validation_status)
            .ok_or_else(|| DomainError::value("Participant validation status is invalid"))?;
        if let Some(value) = &fields.package_sha256 {
            validate_authority_identity(value, "Participant package SHA-256", true)?;
        }
        if let Some(value) = &fields.schema_id {
            validate_authority_identity(value, "Participant schema identity", false)?;
        }
        if let Some(value) = &fields.schema_sha256 {
            validate_authority_identity(value, "Participant schema SHA-256", true)?;
        }
        if let Some(value) = &fields.adaptation_id {
            validate_authority_identity(value, "Participant adaptation identity", false)?;
        }
        if status == ParticipantValidationStatus::Validated
            && (fields.package_sha256.is_none()
                || fields.schema_id.is_none()
                || fields.schema_sha256.is_none())
        {
            return Err(DomainError::value(
                "Validated participants require exact package and schema identity",
            ));
        }
        let mut fields = fields;
        fields.validation_status = status.as_str().to_owned();
        Ok(Self { fields, status })
    }

    pub fn participant_id(&self) -> &str {
        &self.fields.participant_id
    }
    pub fn kind(&self) -> &str {
        &self.fields.kind
    }
    pub fn package_id(&self) -> &str {
        &self.fields.package_id
    }
    pub fn package_version(&self) -> &str {
        &self.fields.package_version
    }
    pub fn data(&self) -> &JsonMap {
        &self.fields.data
    }
    pub fn package_sha256(&self) -> Option<&str> {
        self.fields.package_sha256.as_deref()
    }
    pub fn schema_id(&self) -> Option<&str> {
        self.fields.schema_id.as_deref()
    }
    pub fn schema_sha256(&self) -> Option<&str> {
        self.fields.schema_sha256.as_deref()
    }
    pub fn validation_status(&self) -> ParticipantValidationStatus {
        self.status
    }
    pub fn adaptation_id(&self) -> Option<&str> {
        self.fields.adaptation_id.as_deref()
    }
    /// The validated fields, for callers that rebuild a changed participant.
    pub fn fields(&self) -> &ParticipantFields {
        &self.fields
    }
}

/// One namespaced campaign state value (`StateValue`).
#[derive(Debug, Clone, PartialEq)]
pub struct StateValue {
    namespace: String,
    key: String,
    value: Json,
}

impl StateValue {
    pub fn new(namespace: impl Into<String>, key: impl Into<String>, value: Json) -> DomainResult<Self> {
        let state = Self { namespace: namespace.into(), key: key.into(), value };
        validate_authority_identity(&state.namespace, "State namespace", false)?;
        validate_authority_identity(&state.key, "State key", false)?;
        Ok(state)
    }
    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn value(&self) -> &Json {
        &self.value
    }
}

/// One state write produced by a mechanic, without validation.
#[derive(Debug, Clone, PartialEq)]
pub struct StateMutation {
    pub namespace: String,
    pub key: String,
    pub value: Json,
}

/// Replace live character data without changing its exact package or schema.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticipantMutation {
    pub participant_id: String,
    pub data: JsonMap,
}

/// One bounded package-authored option shown by the trusted owner UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MechanicsChoiceOption {
    pub option_id: String,
    pub label: String,
}

/// A rules-neutral post-result choice emitted by one deterministic mechanic.
#[derive(Debug, Clone, Eq)]
pub struct MechanicsChoiceRequest {
    pub choice_id: String,
    pub prompt: String,
    pub options: Vec<MechanicsChoiceOption>,
    /// The option that means "no", when the Ruleset raises the question as an offer inside an
    /// action that goes on without it. Setting such a question aside carries on with this option;
    /// setting any other question aside drops the whole action that asked.
    pub decline: Option<String>,
}

/// The question the player saw: its identity, words and options. `decline` is left out, so a
/// question saved before its Ruleset declared one is still the same question.
impl PartialEq for MechanicsChoiceRequest {
    fn eq(&self, other: &Self) -> bool {
        self.choice_id == other.choice_id && self.prompt == other.prompt && self.options == other.options
    }
}

/// One authorized answer retained while the same deterministic action continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MechanicsChoiceAnswer {
    pub resolution_id: String,
    pub request: MechanicsChoiceRequest,
    pub option_id: String,
    pub session_id: Option<String>,
    /// The player set the offer aside; `option_id` is its `decline`, not an answer they gave.
    pub set_aside: bool,
}

/// The sole owner-authorized input injected when a pending mechanic resumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MechanicsChoiceResolution {
    pub choice_id: String,
    pub option_id: String,
    pub expected_request: MechanicsChoiceRequest,
    pub prior_answers: Vec<MechanicsChoiceAnswer>,
}

/// Immutable data-only input; it deliberately exposes no database authority.
#[derive(Debug, Clone, PartialEq)]
pub struct MechanicContext {
    pub campaign_id: String,
    /// The campaign's saved revision the call began from.
    pub campaign_revision: i64,
    pub turn_id: String,
    pub action_id: String,
    pub state: JsonMap,
    pub parameters: JsonMap,
    pub participants: JsonMap,
    pub choice_resolution: Option<MechanicsChoiceResolution>,
    /// The player asked for this themselves, with a control or a card, rather than through the
    /// Game Master.
    pub by_player: bool,
}

/// One answer to a pending mechanics choice. Plain data; the owner checks it when it resolves
/// the choice.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolveMechanicsChoiceCommand {
    pub campaign_id: String,
    pub action_id: String,
    pub resolution_id: String,
    pub owner_id: String,
    pub expected_revision: i64,
    pub choice_id: String,
    pub option_id: String,
    /// `session_id`, `None` by default.
    pub session_id: Option<String>,
    /// `choice_sequence`, `0` by default.
    pub choice_sequence: i64,
}

/// The player sets a pending mechanics choice aside instead of answering it. Plain data; the owner
/// checks it when it carries it out.
#[derive(Debug, Clone, PartialEq)]
pub struct SetMechanicsChoiceAsideCommand {
    pub campaign_id: String,
    pub action_id: String,
    /// This request's own identity: the same one again returns what it already did.
    pub request_id: String,
    pub owner_id: String,
    pub choice_id: String,
    pub choice_sequence: i64,
    pub session_id: Option<String>,
}

/// One requested mechanic execution.
///
/// Plain data; the owner checks it when it executes the action (a boolean or negative
/// `expected_revision` is refused there).
#[derive(Debug, Clone, PartialEq)]
pub struct ActionCommand {
    pub campaign_id: String,
    pub action_id: String,
    pub idempotency_key: String,
    pub owner_id: String,
    pub writer: WriterRole,
    pub expected_revision: i64,
    pub turn_id: String,
    pub package_id: String,
    pub tool_name: String,
    pub parameters: JsonMap,
    /// `initiating_session_id`, `None` by default.
    pub initiating_session_id: Option<String>,
}

/// What one mechanic returns (`MechanicOutcome`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MechanicOutcome {
    pub result: JsonMap,
    pub mutations: Vec<StateMutation>,
    pub consequences: Vec<JsonMap>,
    pub choice: Option<MechanicsChoiceRequest>,
    pub participant_mutations: Vec<ParticipantMutation>,
}

/// Whether `name` is a private channel family after separator and camel-case normalisation.
///
/// Normalising inserts spaces at camel-case boundaries, case-folds, splits on `[^a-z0-9]+` and
/// joins the tokens again. The spaces and separators all vanish in the join, so the compact
/// form is the ASCII lowercase letters and digits of the case-folded name, in order.
pub fn is_reserved_canonical_channel(name: &str) -> bool {
    let compact: String =
        text::casefold(name).chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect();
    let has = |needle: &str| compact.contains(needle);
    let private_qualifier =
        ["private", "raw", "provider", "chain", "hidden", "internal"].iter().any(|q| has(q));
    if has("reasoning") && private_qualifier {
        return true;
    }
    if has("thought") && private_qualifier {
        return true;
    }
    if has("monologue") && private_qualifier {
        return true;
    }
    if has("scratchpad") {
        return true;
    }
    if (has("modelresponse") || has("modeloutput")) && private_qualifier {
        return true;
    }
    if has("chainofthought") || has("thoughtchain") {
        return true;
    }
    if has("diagnostic") {
        return true;
    }
    if has("traceback") {
        return true;
    }
    if has("stacktrace") || has("tracestack") {
        return true;
    }
    has("trace") && (has("inspector") || has("private"))
}

/// `canonical_payload_is_safe(value)`: no private or internal structural channel at any depth.
pub fn canonical_payload_is_safe(value: &Json) -> bool {
    match value {
        Json::Object(map) => map_is_safe(map),
        Json::Array(items) => items.iter().all(canonical_payload_is_safe),
        _ => true,
    }
}

fn map_is_safe(map: &JsonMap) -> bool {
    map.iter().all(|(key, item)| !is_reserved_canonical_channel(key) && canonical_payload_is_safe(item))
}

/// Validates every successful mechanic output before any canonical write.
pub fn mechanic_outcome_is_safe(outcome: &MechanicOutcome) -> bool {
    // Sylvia's own records of how a question was settled; a Ruleset can't write them.
    if ["mechanics_choice_answers", "set_aside"].iter().any(|key| outcome.result.contains_key(*key)) {
        return false;
    }
    if !map_is_safe(&outcome.result) {
        return false;
    }
    if let Some(choice) = &outcome.choice {
        if !(2..=16).contains(&choice.options.len()) || choice.prompt.len() > 4096 {
            return false;
        }
        if validate_authority_identity(&choice.choice_id, "Mechanics choice identity", false).is_err() {
            return false;
        }
        let mut option_ids = HashSet::new();
        for option in &choice.options {
            if option.label.is_empty() || option.label.len() > 1024 {
                return false;
            }
            if validate_authority_identity(&option.option_id, "Mechanics option identity", false).is_err() {
                return false;
            }
            if !option_ids.insert(option.option_id.as_str()) {
                return false;
            }
        }
        if choice.decline.as_deref().is_some_and(|decline| !option_ids.contains(decline)) {
            return false;
        }
        if !outcome.mutations.is_empty()
            || !outcome.consequences.is_empty()
            || !outcome.participant_mutations.is_empty()
        {
            return false;
        }
    }
    let mut participant_ids = HashSet::new();
    for mutation in &outcome.participant_mutations {
        if mutation.participant_id.is_empty()
            || !participant_ids.insert(mutation.participant_id.as_str())
            || !map_is_safe(&mutation.data)
        {
            return false;
        }
    }
    if let Some(status) = outcome.result.get("status") {
        if !status.is_null() && !status.is_string() {
            return false;
        }
    }
    for consequence in &outcome.consequences {
        if !map_is_safe(consequence) {
            return false;
        }
        match consequence.get("kind") {
            None | Some(Json::Null) => {}
            Some(Json::String(kind)) if kind == "participant_updated" || kind.is_empty() => return false,
            Some(Json::String(_)) => {}
            Some(_) => return false,
        }
    }
    for mutation in &outcome.mutations {
        if is_reserved_canonical_channel(&mutation.namespace)
            || is_reserved_canonical_channel(&mutation.key)
            || !canonical_payload_is_safe(&mutation.value)
        {
            return false;
        }
    }
    true
}

/// `validate_response_blocks(value)`: one ordered player-safe GM response block list.
pub fn validate_response_blocks(value: &Json) -> DomainResult<Vec<JsonMap>> {
    let items = match value {
        Json::Array(items) if !items.is_empty() => items,
        _ => return Err(DomainError::value("Response blocks must be a non-empty sequence")),
    };
    let mut blocks = Vec::with_capacity(items.len());
    for item in items {
        let Json::Object(item) = item else {
            return Err(DomainError::value("Each response block must be an object"));
        };
        let kind = item.get("kind").and_then(Json::as_str);
        // A saved line keeps who spoke it (`speaker_id`), so its label can follow that
        // speaker's current visibility when shown; older saved lines have no identity.
        let expected: &[&str] = match (kind, item.contains_key("speaker_id")) {
            (Some("npc_dialogue"), true) => &["kind", "speaker_id", "speaker_label", "text"],
            (Some("npc_dialogue"), false) => &["kind", "speaker_label", "text"],
            _ => &["kind", "text"],
        };
        let keys_match = item.len() == expected.len() && expected.iter().all(|key| item.contains_key(*key));
        let text_ok =
            item.get("text").and_then(Json::as_str).is_some_and(|text| !text::strip(text).is_empty());
        if !matches!(kind, Some("narration" | "npc_dialogue" | "ooc")) || !keys_match || !text_ok {
            return Err(DomainError::value("Response block fields are invalid"));
        }
        if kind == Some("npc_dialogue")
            && !item
                .get("speaker_label")
                .and_then(Json::as_str)
                .is_some_and(|label| !text::strip(label).is_empty())
        {
            return Err(DomainError::value("NPC dialogue requires a safe speaker label"));
        }
        if let Some(speaker_id) = item.get("speaker_id") {
            validate_authority_identity_value(speaker_id, "Response speaker identity", false)?;
        }
        blocks.push(item.clone());
    }
    Ok(blocks)
}

/// `response_blocks_text(blocks)`: the stable labelled-text fallback.
pub fn response_blocks_text(blocks: &Json) -> DomainResult<String> {
    let validated = validate_response_blocks(blocks)?;
    let text = |block: &JsonMap, key: &str| block[key].as_str().unwrap_or_default().to_owned();
    Ok(validated
        .iter()
        .map(|block| match block["kind"].as_str() {
            Some("npc_dialogue") => format!("{}: {}", text(block, "speaker_label"), text(block, "text")),
            Some("ooc") => format!("OOC — Sylvia: {}", text(block, "text")),
            _ => text(block, "text"),
        })
        .collect::<Vec<_>>()
        .join("\n\n"))
}

/// The label of an NPC line whose speaker the campaign does not show the player.
pub const UNKNOWN_SPEAKER_LABEL: &str = "Unknown speaker";

/// The label a Campaign Entity speaker has now: its name while its latest record is active and
/// `player_known`, otherwise [`UNKNOWN_SPEAKER_LABEL`]. `None` when no entity record has this
/// identity, so the label a line was saved with stands. A turn's saved lines get the same
/// label from the GM's response projection when the turn is saved.
pub fn entity_speaker_label(continuity: &CampaignContinuityView, speaker_id: &str) -> Option<String> {
    let record = continuity
        .records
        .iter()
        .filter(|record| record.kind == "entity" && record.record_id == speaker_id)
        .max_by_key(|record| record.admitted_revision)?;
    let known = record.payload.get("visibility").and_then(Json::as_str) == Some("player_known");
    let name = record.payload.get("name").and_then(Json::as_str).filter(|name| !text::strip(name).is_empty());
    Some(match name {
        Some(name) if known && record.status == "active" => name.to_owned(),
        _ => UNKNOWN_SPEAKER_LABEL.to_owned(),
    })
}

/// A TALK as the player sees it now, saved or live: each NPC line that kept its speaker's identity
/// is labelled from that speaker's current visibility, and the fallback text follows. The identity
/// stays only while the line shows that speaker's name (the page's portrait slot reads it); a line
/// labelled [`UNKNOWN_SPEAKER_LABEL`] drops it, so a hidden speaker's identity never shows. Other
/// projections, and lines without an identity, are left as they are.
pub fn label_current_speakers(projection: &mut PlayerProjection, continuity: &CampaignContinuityView) {
    if projection.kind != PlayerProjectionKind::Talk {
        return;
    }
    let Some(Json::Array(blocks)) = projection.safe_payload.get_mut("response_blocks") else { return };
    for fields in blocks.iter_mut().filter_map(Json::as_object_mut) {
        let Some(Json::String(speaker_id)) = fields.shift_remove("speaker_id") else { continue };
        if let Some(label) = entity_speaker_label(continuity, &speaker_id) {
            fields.insert("speaker_label".into(), label.into());
        }
        if fields.get("speaker_label").and_then(Json::as_str) != Some(UNKNOWN_SPEAKER_LABEL) {
            fields.insert("speaker_id".into(), speaker_id.into());
        }
    }
    // Saved blocks were admitted with their text and a label is never blank, so this holds.
    if let Ok(text) = response_blocks_text(&projection.safe_payload["response_blocks"]) {
        projection.safe_payload.insert("text".into(), text.clone().into());
        projection.text = Some(text);
    }
}

/// A saved TALK's payload as the session history gives it to the player's page: without any
/// speaker's identity. The history keeps each line as it was saved, not as its speaker is shown
/// now, so the page takes a speaker's identity only from the player projection
/// ([`label_current_speakers`]), never from the history.
pub fn without_speaker_identities(payload: &mut Json) {
    let Some(Json::Array(blocks)) = payload.get_mut("response_blocks") else { return };
    for fields in blocks.iter_mut().filter_map(Json::as_object_mut) {
        fields.shift_remove("speaker_id");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_messages_match_python() {
        let message =
            |value: &str, sha: bool| validate_authority_identity(value, "X", sha).unwrap_err().to_string();
        assert_eq!(message(" ", false), "X must be a non-whitespace string");
        assert_eq!(message("\x1ca", false), "X must not have leading or trailing whitespace");
        assert_eq!(message("ABC", true), "X must be 64 lowercase hexadecimal characters");
        assert!(validate_authority_identity("a b", "X", false).is_ok());
    }

    #[test]
    fn writer_matrix() {
        assert!(lifecycle_writer_is_legal(LifecycleState::Active, WriterRole::Dm));
        assert!(!lifecycle_writer_is_legal(LifecycleState::Active, WriterRole::None));
        assert!(lifecycle_writer_is_legal(LifecycleState::Archived, WriterRole::None));
        assert!(!lifecycle_writer_is_legal(LifecycleState::Tombstoned, WriterRole::Builder));
    }

    #[test]
    fn enums_round_trip() {
        for role in PackageRole::ALL {
            assert_eq!(PackageRole::parse(role.as_str()), Some(*role));
        }
        assert_eq!(PackageRole::parse("Primary"), None);
    }

    fn entity(
        record_id: &str,
        name: &str,
        visibility: &str,
        status: &str,
        revision: i64,
    ) -> CampaignContinuityRecord {
        CampaignContinuityRecord {
            entry_id: format!("entry-{record_id}-{revision}"),
            record_id: record_id.into(),
            kind: "entity".into(),
            status: status.into(),
            payload: owned_payload(&serde_json::json!({"name": name, "visibility": visibility})).unwrap(),
            basis_message_ids: Vec::new(),
            admitted_revision: revision,
            operation_id: None,
        }
    }

    fn continuity(records: Vec<CampaignContinuityRecord>) -> CampaignContinuityView {
        CampaignContinuityView { records, ..Default::default() }
    }

    #[test]
    fn saved_dialogue_may_keep_its_speaker_identity() {
        let block = |speaker_id: Json| serde_json::json!([{"kind": "npc_dialogue", "speaker_id": speaker_id, "speaker_label": "Unknown speaker", "text": "Hi."}]);
        let admitted = validate_response_blocks(&block("harbourmaster".into())).unwrap();
        assert_eq!(admitted[0]["speaker_id"], "harbourmaster");
        assert_eq!(response_blocks_text(&block("harbourmaster".into())).unwrap(), "Unknown speaker: Hi.");
        for bad in [Json::from(" "), Json::from(" pell"), Json::from(3)] {
            let refused = validate_response_blocks(&block(bad)).unwrap_err().to_string();
            assert!(refused.starts_with("Response speaker identity must"), "{refused}");
        }
    }

    #[test]
    fn narration_never_carries_a_speaker_identity() {
        let blocks = serde_json::json!([{"kind": "narration", "speaker_id": "pell", "text": "Wind."}]);
        assert_eq!(
            validate_response_blocks(&blocks).unwrap_err().to_string(),
            "Response block fields are invalid"
        );
    }

    #[test]
    fn entity_speaker_label_follows_current_visibility() {
        let hidden = continuity(vec![entity("pell", "Corwin Pell", "gm_private", "active", 3)]);
        assert_eq!(entity_speaker_label(&hidden, "pell").as_deref(), Some(UNKNOWN_SPEAKER_LABEL));
        let revealed = continuity(vec![
            entity("pell", "Corwin Pell", "gm_private", "active", 3),
            entity("pell", "Corwin Pell", "player_known", "active", 7),
        ]);
        assert_eq!(entity_speaker_label(&revealed, "pell").as_deref(), Some("Corwin Pell"));
        let retired = continuity(vec![entity("pell", "Corwin Pell", "player_known", "retired", 9)]);
        assert_eq!(entity_speaker_label(&retired, "pell").as_deref(), Some(UNKNOWN_SPEAKER_LABEL));
        let blank = continuity(vec![entity("pell", " ", "player_known", "active", 9)]);
        assert_eq!(entity_speaker_label(&blank, "pell").as_deref(), Some(UNKNOWN_SPEAKER_LABEL));
        assert_eq!(entity_speaker_label(&revealed, "agna"), None, "not an entity: the saved label stands");
    }

    fn saved_talk(payload: serde_json::Value, provisional: bool) -> PlayerProjection {
        let safe_payload = owned_payload(&payload).unwrap();
        PlayerProjection {
            kind: PlayerProjectionKind::Talk,
            sequence: Some(4),
            text: safe_payload["text"].as_str().map(str::to_owned),
            safe_payload,
            collapsed_by_default: false,
            provisional,
            action_id: None,
            attempt_id: Some("attempt".into()),
        }
    }

    #[test]
    fn saved_lines_take_current_labels_and_keep_only_shown_identities() {
        let saved = serde_json::json!({
            "text": "Unknown speaker: Welcome.

The quay is quiet.

Mara: Hello.

Unknown speaker: Psst.",
            "response_blocks": [
                {"kind": "npc_dialogue", "speaker_id": "pell", "speaker_label": "Unknown speaker", "text": "Welcome."},
                {"kind": "narration", "text": "The quay is quiet."},
                {"kind": "npc_dialogue", "speaker_label": "Mara", "text": "Hello."},
                {"kind": "npc_dialogue", "speaker_id": "smuggler", "speaker_label": "Unknown speaker", "text": "Psst."},
            ],
        });
        let view = continuity(vec![
            entity("pell", "Corwin Pell", "gm_private", "active", 3),
            entity("smuggler", "Vess the Knife", "gm_private", "active", 4),
            entity("pell", "Corwin Pell", "player_known", "active", 7),
        ]);
        let mut shown = saved_talk(saved.clone(), false);
        label_current_speakers(&mut shown, &view);
        assert_eq!(
            shown.safe_payload["response_blocks"],
            serde_json::json!([
                {"kind": "npc_dialogue", "speaker_label": "Corwin Pell", "text": "Welcome.", "speaker_id": "pell"},
                {"kind": "narration", "text": "The quay is quiet."},
                {"kind": "npc_dialogue", "speaker_label": "Mara", "text": "Hello."},
                {"kind": "npc_dialogue", "speaker_label": "Unknown speaker", "text": "Psst."},
            ])
        );
        assert!(
            !serde_json::to_string(&shown.safe_payload).unwrap().contains("smuggler"),
            "a hidden speaker's identity never shows"
        );
        let text = "Corwin Pell: Welcome.

The quay is quiet.

Mara: Hello.

Unknown speaker: Psst.";
        assert_eq!(shown.safe_payload["text"], text);
        assert_eq!(shown.text.as_deref(), Some(text));
        assert!(
            !serde_json::to_string(&shown.safe_payload).unwrap().contains("Vess"),
            "a hidden name never shows"
        );
        // A live line follows the same rule as a saved one.
        let mut live = saved_talk(saved.clone(), true);
        label_current_speakers(&mut live, &view);
        assert_eq!(live.safe_payload, shown.safe_payload, "a live line is labelled as a saved one is");
        assert!(live.provisional);
        let mut history = saved.clone();
        without_speaker_identities(&mut history);
        let history = serde_json::to_string(&history).unwrap();
        assert!(!history.contains("pell") && !history.contains("smuggler"), "{history}");
        let mut plain = saved_talk(serde_json::json!({"text": "Wind."}), false);
        let before = plain.clone();
        label_current_speakers(&mut plain, &view);
        assert_eq!(plain, before);
    }
}
