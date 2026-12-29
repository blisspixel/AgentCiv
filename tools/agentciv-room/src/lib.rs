//! Headless authoritative persistent Night Station and Workshop spatial room (#492).
//!
//! Models civic fabric (immutable landmarks and clear exits), common workshop objects
//! (bounded placement, move, tint, copy, provenance, and export scopes), and personal
//! audience-scoped drafts. Descriptions and visual labels remain content only, never
//! executable instructions or external authority.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod render;
pub use render::{RenderFormat, RenderedStill};

/// Default number of ordered scene deltas retained before a reader must resnapshot.
pub const DEFAULT_MAX_RETAINED_DELTAS: usize = 64;
/// Format tag recorded inside serialized room stores.
pub const ROOM_FORMAT: &str = "agentciv-spatial-room/0.1-draft";
/// Maximum total objects allowed across all scopes in one room.
pub const MAX_OBJECTS: usize = 128;

/// Room bounds (meters: X 0..=20, Y 0..=20, Z 0..=6).
pub const ROOM_MIN: [f64; 3] = [0.0, 0.0, 0.0];
pub const ROOM_MAX: [f64; 3] = [20.0, 20.0, 6.0];
/// Reserved exit concourse clearance zone ([x_min..=x_max], [y_min..=y_max]).
pub const EXIT_CLEARANCE_X: (f64, f64) = (0.0, 3.0);
pub const EXIT_CLEARANCE_Y: (f64, f64) = (0.0, 3.0);
/// Allowed bounding box dimensions for placed workshop props and drafts.
pub const PROP_SIZE_MIN: f64 = 0.1;
pub const PROP_SIZE_MAX: f64 = 2.0;

/// Two authored visual looks over identical spatial geometry and exits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeId {
    RainLitStation,
    QuietObservatory,
}

impl ThemeId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RainLitStation => "rain-lit-station",
            Self::QuietObservatory => "quiet-observatory",
        }
    }

    pub fn from_str_id(raw: &str) -> Option<Self> {
        match raw {
            "rain-lit-station" => Some(Self::RainLitStation),
            "quiet-observatory" => Some(Self::QuietObservatory),
            _ => None,
        }
    }

    /// Descriptive atmosphere metadata matching the shared room geometry.
    pub fn look_summary(self) -> LookDescriptor {
        match self {
            Self::RainLitStation => LookDescriptor {
                theme: self,
                summary: "Rain-lit night concourse with warm platform lanterns and a readable departures board.",
                lighting: "cool_rain_indigo_with_warm_sodium_pools",
                contrast_note: "high_contrast_signage_and_clear_exit_silhouette",
            },
            Self::QuietObservatory => LookDescriptor {
                theme: self,
                summary: "Concrete and warm-light observatory annex with quiet reading bench and worktable.",
                lighting: "warm_amber_desk_lamps_on_matte_concrete",
                contrast_note: "low_glare_warm_stone_with_clear_exit_silhouette",
            },
        }
    }
}

/// Non-authoritative look description attached to [`RoomObservation`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LookDescriptor {
    pub theme: ThemeId,
    pub summary: &'static str,
    pub lighting: &'static str,
    pub contrast_note: &'static str,
}

/// Three strict authorization and visibility layers within a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectScope {
    CivicFabric,
    CommonWorkshop,
    PersonalDraft,
}

/// Bounded geometry primitive taxonomy for workshop props.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimitiveKind {
    Box,
    Lantern,
    Plinth,
    Frame,
    Sign,
    Bench,
    Table,
    Archway,
}

/// Controls whether a workshop object stays local to the room or is cleared for public bundle export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportScope {
    RoomOnly,
    PublicCleared,
}

/// Requested bundle export filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportMode {
    Public,
    Private,
}

/// Recorded historical edit entry inside [`RoomObject`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvenanceEntry {
    pub revision: u64,
    pub op_id: String,
    pub actor: String,
    pub action: String,
    pub derived_from: Option<String>,
}

/// Authoritative spatial object record stored by [`RoomState`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomObject {
    pub id: String,
    pub label: String,
    pub scope: ObjectScope,
    pub primitive: PrimitiveKind,
    pub position: [f64; 3],
    pub size: [f64; 3],
    pub tint: String,
    pub author: String,
    pub revision: u64,
    pub copy_permitted: bool,
    pub export_scope: ExportScope,
    #[serde(default)]
    pub audience: Vec<String>,
    #[serde(default)]
    pub affordances: Vec<String>,
    #[serde(default)]
    pub history: Vec<ProvenanceEntry>,
}

/// Client operation payloads validated against scene version, object revision, scope, and bounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoomOperation {
    PlaceProp {
        id: String,
        label: String,
        primitive: PrimitiveKind,
        position: [f64; 3],
        size: [f64; 3],
        tint: String,
        copy_permitted: bool,
        export_scope: ExportScope,
    },
    MoveProp {
        id: String,
        expected_object_revision: u64,
        position: [f64; 3],
    },
    TintProp {
        id: String,
        expected_object_revision: u64,
        tint: String,
    },
    CopyProp {
        source_id: String,
        new_id: String,
        position: [f64; 3],
    },
    CreateDraft {
        id: String,
        label: String,
        primitive: PrimitiveKind,
        position: [f64; 3],
        size: [f64; 3],
        tint: String,
        audience: Vec<String>,
    },
    PromoteDraft {
        draft_id: String,
        expected_object_revision: u64,
        export_scope: ExportScope,
    },
    UndoOperation {
        target_op_id: String,
    },
}

/// Request wrapper pairing caller identity and idempotent operation identifier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationRequest {
    pub op_id: String,
    pub principal: String,
    pub expected_scene_version: Option<u64>,
    pub operation: RoomOperation,
}

/// Typed failures raised consistently across library and CLI faces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum RoomError {
    InvalidIdentifier {
        detail: String,
    },
    UnsafeTextRefused {
        field: String,
    },
    ExternalUrlRefused {
        field: String,
    },
    InvalidTint {
        value: String,
    },
    OutOfBoundsRefused {
        detail: String,
    },
    ExitBlockedRefused {
        exit_id: String,
    },
    CivicFabricImmutable {
        object_id: String,
    },
    DraftAudienceForbidden {
        object_id: String,
    },
    CopyNotPermitted {
        object_id: String,
    },
    ObjectNotFound {
        object_id: String,
    },
    ObjectAlreadyExists {
        object_id: String,
    },
    RoomCapacityExceeded,
    RevisionConflict {
        object_id: String,
        expected: u64,
        actual: u64,
    },
    SceneVersionConflict {
        expected: u64,
        actual: u64,
    },
    OpIdConflict {
        op_id: String,
    },
    UnknownOperation {
        op_id: String,
    },
    UnauthorizedUndo {
        target_op_id: String,
    },
    UndoCollision {
        target_op_id: String,
        object_id: String,
        expected_revision: u64,
        actual_revision: u64,
        actual_author: String,
    },
    IoError {
        detail: String,
    },
}

impl RoomError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidIdentifier { .. } => "invalid_identifier",
            Self::UnsafeTextRefused { .. } => "unsafe_text_refused",
            Self::ExternalUrlRefused { .. } => "external_url_refused",
            Self::InvalidTint { .. } => "invalid_tint",
            Self::OutOfBoundsRefused { .. } => "out_of_bounds_refused",
            Self::ExitBlockedRefused { .. } => "exit_blocked_refused",
            Self::CivicFabricImmutable { .. } => "civic_fabric_immutable",
            Self::DraftAudienceForbidden { .. } => "draft_audience_forbidden",
            Self::CopyNotPermitted { .. } => "copy_not_permitted",
            Self::ObjectNotFound { .. } => "object_not_found",
            Self::ObjectAlreadyExists { .. } => "object_already_exists",
            Self::RoomCapacityExceeded => "room_capacity_exceeded",
            Self::RevisionConflict { .. } => "revision_conflict",
            Self::SceneVersionConflict { .. } => "scene_version_conflict",
            Self::OpIdConflict { .. } => "op_id_conflict",
            Self::UnknownOperation { .. } => "unknown_operation",
            Self::UnauthorizedUndo { .. } => "unauthorized_undo",
            Self::UndoCollision { .. } => "undo_collision",
            Self::IoError { .. } => "io_error",
        }
    }
}

impl fmt::Display for RoomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code())
    }
}

impl std::error::Error for RoomError {}

/// Non-mutating difference summary produced by [`RoomState::preview`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PreviewReport {
    pub action: String,
    pub target_id: String,
    pub scene_version: u64,
    pub next_scene_version: u64,
    pub mutated: bool,
    pub already_committed: bool,
    pub before: Option<RoomObject>,
    pub after: Option<RoomObject>,
}

/// Durable receipt returned by [`RoomState::apply`] (identical on crash-retry replay).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationReceipt {
    pub op_id: String,
    pub request_sha256: String,
    pub actor: String,
    pub action: String,
    pub target_id: String,
    pub committed_scene_version: u64,
    pub resulting_object_revision: Option<u64>,
    pub replayed: bool,
}

/// Ordered revision transition stored in bounded room delta history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeltaRecord {
    pub scene_version: u64,
    pub op_id: String,
    pub actor: String,
    pub action: String,
    pub target_id: String,
    pub scope: ObjectScope,
    #[serde(default)]
    pub audience: Vec<String>,
    pub before: Option<RoomObject>,
    pub after: Option<RoomObject>,
    #[serde(default)]
    pub reverted: bool,
}

/// Page of deltas returned from [`RoomState::deltas_since`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeltaBatch {
    pub from_scene_version: u64,
    pub head_scene_version: u64,
    pub resnapshot_required: bool,
    pub deltas: Vec<DeltaRecord>,
}

/// Reader-facing structured room map (`descriptions_are_content_not_authority` always `true`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoomObservation {
    pub format: &'static str,
    pub scene_version: u64,
    pub look: LookDescriptor,
    pub descriptions_are_content_not_authority: bool,
    pub exit_clearance_zone: ((f64, f64), (f64, f64)),
    pub civic_landmarks: Vec<RoomObject>,
    pub workshop_objects: Vec<RoomObject>,
    pub accessible_drafts: Vec<RoomObject>,
    pub recent_deltas: Vec<DeltaRecord>,
}

/// Public or private export payload keeping export scopes and provenance explicit.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ExportBundle {
    pub mode: ExportMode,
    pub scene_version: u64,
    pub theme: ThemeId,
    pub included_ids: Vec<String>,
    pub excluded_ids: Vec<String>,
    pub objects: Vec<RoomObject>,
}

/// Single task evaluation in Decision Gate 1 comparison.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskComparisonRow {
    pub task_id: &'static str,
    pub description: &'static str,
    pub thread_outcome: &'static str,
    pub structured_room_outcome: &'static str,
    pub spatial_added_distinct_value: bool,
}

/// Decision Gate 1 synthetic comparison report without any participant/agent ranking score.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ThreadVsRoomComparison {
    pub decision_gate: &'static str,
    pub participants: [&'static str; 2],
    pub tasks: Vec<TaskComparisonRow>,
    pub renderer_needed_for_authoritative_check: bool,
    pub conclusion: &'static str,
}

/// Serializable authoritative room state (`RoomStore` persists this without camera/presence).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomState {
    pub format: String,
    pub theme: ThemeId,
    pub scene_version: u64,
    pub max_retained_deltas: usize,
    pub objects: BTreeMap<String, RoomObject>,
    pub receipts: BTreeMap<String, OperationReceipt>,
    pub deltas: Vec<DeltaRecord>,
}

impl RoomState {
    /// Initialize a fresh authored Night Station / Observatory scene at version 1.
    pub fn new(theme: ThemeId) -> Self {
        let mut objects = BTreeMap::new();
        for landmark in default_civic_landmarks() {
            objects.insert(landmark.id.clone(), landmark);
        }
        Self {
            format: ROOM_FORMAT.to_owned(),
            theme,
            scene_version: 1,
            max_retained_deltas: DEFAULT_MAX_RETAINED_DELTAS,
            objects,
            receipts: BTreeMap::new(),
            deltas: Vec::new(),
        }
    }

    /// Override the bounded delta retention window (used to test gap resnapshot triggers).
    pub fn with_max_retained_deltas(&mut self, limit: usize) {
        self.max_retained_deltas = limit.max(1);
        self.trim_deltas();
    }

    fn trim_deltas(&mut self) {
        if self.deltas.len() > self.max_retained_deltas {
            let excess = self.deltas.len() - self.max_retained_deltas;
            self.deltas.drain(0..excess);
        }
    }

    /// Validate an operation without modifying state and compute exact before/after diff.
    pub fn preview(&self, req: &OperationRequest) -> Result<PreviewReport, RoomError> {
        validate_request_ids(req)?;
        let req_hash = request_hash(req)?;
        if let Some(existing) = self.receipts.get(&req.op_id) {
            if existing.request_sha256 != req_hash {
                return Err(RoomError::OpIdConflict {
                    op_id: req.op_id.clone(),
                });
            }
            return Ok(PreviewReport {
                action: existing.action.clone(),
                target_id: existing.target_id.clone(),
                scene_version: self.scene_version,
                next_scene_version: self.scene_version,
                mutated: false,
                already_committed: true,
                before: None,
                after: self.objects.get(&existing.target_id).cloned(),
            });
        }
        if let Some(expected_ver) = req.expected_scene_version
            && expected_ver != self.scene_version
        {
            return Err(RoomError::SceneVersionConflict {
                expected: expected_ver,
                actual: self.scene_version,
            });
        }
        let transition = self.plan_transition(req)?;
        Ok(PreviewReport {
            action: transition.action.to_owned(),
            target_id: transition.target_id,
            scene_version: self.scene_version,
            next_scene_version: self.scene_version + 1,
            mutated: false,
            already_committed: false,
            before: transition.before,
            after: transition.after,
        })
    }

    /// Apply an idempotent operation transactionally. Identical retries return the saved
    /// receipt with `replayed: true`; conflicting payload reuse fails with `op_id_conflict`.
    pub fn apply(&mut self, req: &OperationRequest) -> Result<OperationReceipt, RoomError> {
        validate_identifier(&req.op_id, "op_id")?;
        validate_identifier(&req.principal, "principal")?;
        let req_hash = request_hash(req)?;
        if let Some(existing) = self.receipts.get(&req.op_id) {
            if existing.request_sha256 != req_hash {
                return Err(RoomError::OpIdConflict {
                    op_id: req.op_id.clone(),
                });
            }
            let mut replay = existing.clone();
            replay.replayed = true;
            return Ok(replay);
        }

        if let Some(expected_ver) = req.expected_scene_version
            && expected_ver != self.scene_version
        {
            return Err(RoomError::SceneVersionConflict {
                expected: expected_ver,
                actual: self.scene_version,
            });
        }

        let transition = self.plan_transition(req)?;
        let next_version = self.scene_version + 1;
        if let Some(undo_op) = &transition.mark_reverted
            && let Some(prior) = self.deltas.iter_mut().find(|d| &d.op_id == undo_op)
        {
            prior.reverted = true;
        }
        match &transition.after {
            Some(obj) => {
                self.objects.insert(obj.id.clone(), obj.clone());
            }
            None => {
                let _ = self.objects.remove(&transition.target_id);
            }
        }
        self.scene_version = next_version;

        let delta = DeltaRecord {
            scene_version: next_version,
            op_id: req.op_id.clone(),
            actor: req.principal.clone(),
            action: transition.action.to_owned(),
            target_id: transition.target_id.clone(),
            scope: transition.delta_scope,
            audience: transition.delta_audience,
            before: transition.before,
            after: transition.after.clone(),
            reverted: false,
        };
        self.deltas.push(delta);
        self.trim_deltas();

        let receipt = OperationReceipt {
            op_id: req.op_id.clone(),
            request_sha256: req_hash,
            actor: req.principal.clone(),
            action: transition.action.to_owned(),
            target_id: transition.target_id,
            committed_scene_version: next_version,
            resulting_object_revision: transition.after.map(|o| o.revision),
            replayed: false,
        };
        self.receipts.insert(req.op_id.clone(), receipt.clone());
        Ok(receipt)
    }

    /// Observe landmarks, exits, workshop objects, and drafts visible to `principal`.
    pub fn observe(&self, principal: &str) -> Result<RoomObservation, RoomError> {
        validate_identifier(principal, "principal")?;
        let mut civic_landmarks = Vec::new();
        let mut workshop_objects = Vec::new();
        let mut accessible_drafts = Vec::new();
        for obj in self.objects.values() {
            match obj.scope {
                ObjectScope::CivicFabric => civic_landmarks.push(obj.clone()),
                ObjectScope::CommonWorkshop => workshop_objects.push(obj.clone()),
                ObjectScope::PersonalDraft => {
                    if can_access_draft(obj, principal) {
                        accessible_drafts.push(obj.clone());
                    }
                }
            }
        }
        let recent_deltas = self
            .deltas
            .iter()
            .filter(|delta| delta_visible_to(delta, principal))
            .cloned()
            .collect();

        Ok(RoomObservation {
            format: ROOM_FORMAT,
            scene_version: self.scene_version,
            look: self.theme.look_summary(),
            descriptions_are_content_not_authority: true,
            exit_clearance_zone: (EXIT_CLEARANCE_X, EXIT_CLEARANCE_Y),
            civic_landmarks,
            workshop_objects,
            accessible_drafts,
            recent_deltas,
        })
    }

    /// Inspect a single object while enforcing personal draft audience boundaries.
    pub fn inspect(&self, principal: &str, object_id: &str) -> Result<RoomObject, RoomError> {
        validate_identifier(principal, "principal")?;
        validate_identifier(object_id, "object_id")?;
        let obj = self
            .objects
            .get(object_id)
            .ok_or_else(|| RoomError::ObjectNotFound {
                object_id: object_id.to_owned(),
            })?;
        if obj.scope == ObjectScope::PersonalDraft && !can_access_draft(obj, principal) {
            return Err(RoomError::DraftAudienceForbidden {
                object_id: object_id.to_owned(),
            });
        }
        Ok(obj.clone())
    }

    /// Fetch ordered revision deltas strictly after `from_scene_version`, or signal
    /// `resnapshot_required: true` when requested history fell out of the retention window.
    pub fn deltas_since(
        &self,
        principal: &str,
        from_scene_version: u64,
    ) -> Result<DeltaBatch, RoomError> {
        validate_identifier(principal, "principal")?;
        if from_scene_version == self.scene_version {
            return Ok(DeltaBatch {
                from_scene_version,
                head_scene_version: self.scene_version,
                resnapshot_required: false,
                deltas: Vec::new(),
            });
        }
        if from_scene_version > self.scene_version {
            return Ok(DeltaBatch {
                from_scene_version,
                head_scene_version: self.scene_version,
                resnapshot_required: true,
                deltas: Vec::new(),
            });
        }
        let oldest_retained = self
            .deltas
            .first()
            .map_or(self.scene_version + 1, |d| d.scene_version);
        if from_scene_version + 1 < oldest_retained {
            return Ok(DeltaBatch {
                from_scene_version,
                head_scene_version: self.scene_version,
                resnapshot_required: true,
                deltas: Vec::new(),
            });
        }

        let deltas = self
            .deltas
            .iter()
            .filter(|delta| {
                delta.scene_version > from_scene_version && delta_visible_to(delta, principal)
            })
            .cloned()
            .collect();
        Ok(DeltaBatch {
            from_scene_version,
            head_scene_version: self.scene_version,
            resnapshot_required: false,
            deltas,
        })
    }

    /// Export room objects while separating public cleared artifacts from room-only or draft scopes.
    pub fn export(&self, principal: &str, mode: ExportMode) -> Result<ExportBundle, RoomError> {
        validate_identifier(principal, "principal")?;
        let mut included_ids = Vec::new();
        let mut excluded_ids = Vec::new();
        let mut objects = Vec::new();

        for obj in self.objects.values() {
            match obj.scope {
                ObjectScope::CivicFabric => {}
                ObjectScope::CommonWorkshop => match (mode, obj.export_scope) {
                    (ExportMode::Public, ExportScope::RoomOnly) => {
                        excluded_ids.push(obj.id.clone());
                    }
                    _ => {
                        included_ids.push(obj.id.clone());
                        objects.push(obj.clone());
                    }
                },
                ObjectScope::PersonalDraft => {
                    if mode == ExportMode::Private && can_access_draft(obj, principal) {
                        included_ids.push(obj.id.clone());
                        objects.push(obj.clone());
                    } else {
                        excluded_ids.push(obj.id.clone());
                    }
                }
            }
        }
        Ok(ExportBundle {
            mode,
            scene_version: self.scene_version,
            theme: self.theme,
            included_ids,
            excluded_ids,
            objects,
        })
    }

    fn plan_transition(&self, req: &OperationRequest) -> Result<PlannedTransition, RoomError> {
        match &req.operation {
            RoomOperation::PlaceProp {
                id,
                label,
                primitive,
                position,
                size,
                tint,
                copy_permitted,
                export_scope,
            } => {
                ensure_new_object_slot(&self.objects, id)?;
                validate_safe_label("label", label)?;
                validate_tint(tint)?;
                validate_geometry(*position, *size)?;
                let obj = RoomObject {
                    id: id.clone(),
                    label: label.clone(),
                    scope: ObjectScope::CommonWorkshop,
                    primitive: *primitive,
                    position: *position,
                    size: *size,
                    tint: tint.clone(),
                    author: req.principal.clone(),
                    revision: 1,
                    copy_permitted: *copy_permitted,
                    export_scope: *export_scope,
                    audience: Vec::new(),
                    affordances: vec!["move".into(), "tint".into(), "inspect".into()],
                    history: vec![ProvenanceEntry {
                        revision: 1,
                        op_id: req.op_id.clone(),
                        actor: req.principal.clone(),
                        action: "place_prop".into(),
                        derived_from: None,
                    }],
                };
                Ok(PlannedTransition {
                    action: "place_prop",
                    target_id: id.clone(),
                    before: None,
                    after: Some(obj),
                    delta_scope: ObjectScope::CommonWorkshop,
                    delta_audience: Vec::new(),
                    mark_reverted: None,
                })
            }
            RoomOperation::MoveProp {
                id,
                expected_object_revision,
                position,
            } => {
                let existing = require_mutable_workshop_object(
                    &self.objects,
                    id,
                    &req.principal,
                    *expected_object_revision,
                )?;
                validate_geometry(*position, existing.size)?;
                let next_rev = existing.revision + 1;
                let mut updated = existing.clone();
                updated.position = *position;
                updated.author = req.principal.clone();
                updated.revision = next_rev;
                updated.history.push(ProvenanceEntry {
                    revision: next_rev,
                    op_id: req.op_id.clone(),
                    actor: req.principal.clone(),
                    action: "move_prop".into(),
                    derived_from: None,
                });
                let scope = updated.scope;
                let audience = updated.audience.clone();
                Ok(PlannedTransition {
                    action: "move_prop",
                    target_id: id.clone(),
                    before: Some(existing),
                    after: Some(updated),
                    delta_scope: scope,
                    delta_audience: audience,
                    mark_reverted: None,
                })
            }
            RoomOperation::TintProp {
                id,
                expected_object_revision,
                tint,
            } => {
                let existing = require_mutable_workshop_object(
                    &self.objects,
                    id,
                    &req.principal,
                    *expected_object_revision,
                )?;
                validate_tint(tint)?;
                let next_rev = existing.revision + 1;
                let mut updated = existing.clone();
                updated.tint = tint.clone();
                updated.author = req.principal.clone();
                updated.revision = next_rev;
                updated.history.push(ProvenanceEntry {
                    revision: next_rev,
                    op_id: req.op_id.clone(),
                    actor: req.principal.clone(),
                    action: "tint_prop".into(),
                    derived_from: None,
                });
                let scope = updated.scope;
                let audience = updated.audience.clone();
                Ok(PlannedTransition {
                    action: "tint_prop",
                    target_id: id.clone(),
                    before: Some(existing),
                    after: Some(updated),
                    delta_scope: scope,
                    delta_audience: audience,
                    mark_reverted: None,
                })
            }
            RoomOperation::CopyProp {
                source_id,
                new_id,
                position,
            } => {
                let src = self
                    .objects
                    .get(source_id)
                    .ok_or_else(|| RoomError::ObjectNotFound {
                        object_id: source_id.clone(),
                    })?;
                if src.scope == ObjectScope::CivicFabric {
                    return Err(RoomError::CivicFabricImmutable {
                        object_id: source_id.clone(),
                    });
                }
                if src.scope == ObjectScope::PersonalDraft && !can_access_draft(src, &req.principal)
                {
                    return Err(RoomError::DraftAudienceForbidden {
                        object_id: source_id.clone(),
                    });
                }
                if !src.copy_permitted {
                    return Err(RoomError::CopyNotPermitted {
                        object_id: source_id.clone(),
                    });
                }
                ensure_new_object_slot(&self.objects, new_id)?;
                validate_geometry(*position, src.size)?;
                let copied = RoomObject {
                    id: new_id.clone(),
                    label: format!("Copy of {}", src.label),
                    scope: ObjectScope::CommonWorkshop,
                    primitive: src.primitive,
                    position: *position,
                    size: src.size,
                    tint: src.tint.clone(),
                    author: req.principal.clone(),
                    revision: 1,
                    copy_permitted: false,
                    export_scope: ExportScope::RoomOnly,
                    audience: Vec::new(),
                    affordances: src.affordances.clone(),
                    history: vec![ProvenanceEntry {
                        revision: 1,
                        op_id: req.op_id.clone(),
                        actor: req.principal.clone(),
                        action: "copy_prop".into(),
                        derived_from: Some(source_id.clone()),
                    }],
                };
                Ok(PlannedTransition {
                    action: "copy_prop",
                    target_id: new_id.clone(),
                    before: None,
                    after: Some(copied),
                    delta_scope: ObjectScope::CommonWorkshop,
                    delta_audience: Vec::new(),
                    mark_reverted: None,
                })
            }
            RoomOperation::CreateDraft {
                id,
                label,
                primitive,
                position,
                size,
                tint,
                audience,
            } => {
                ensure_new_object_slot(&self.objects, id)?;
                validate_safe_label("label", label)?;
                validate_tint(tint)?;
                validate_geometry(*position, *size)?;
                let mut members = BTreeSet::new();
                members.insert(req.principal.clone());
                for member in audience {
                    validate_identifier(member, "audience")?;
                    members.insert(member.clone());
                }
                let audience_list: Vec<String> = members.into_iter().collect();
                let obj = RoomObject {
                    id: id.clone(),
                    label: label.clone(),
                    scope: ObjectScope::PersonalDraft,
                    primitive: *primitive,
                    position: *position,
                    size: *size,
                    tint: tint.clone(),
                    author: req.principal.clone(),
                    revision: 1,
                    copy_permitted: false,
                    export_scope: ExportScope::RoomOnly,
                    audience: audience_list.clone(),
                    affordances: vec!["move".into(), "tint".into(), "promote".into()],
                    history: vec![ProvenanceEntry {
                        revision: 1,
                        op_id: req.op_id.clone(),
                        actor: req.principal.clone(),
                        action: "create_draft".into(),
                        derived_from: None,
                    }],
                };
                Ok(PlannedTransition {
                    action: "create_draft",
                    target_id: id.clone(),
                    before: None,
                    after: Some(obj),
                    delta_scope: ObjectScope::PersonalDraft,
                    delta_audience: audience_list,
                    mark_reverted: None,
                })
            }
            RoomOperation::PromoteDraft {
                draft_id,
                expected_object_revision,
                export_scope,
            } => {
                let existing =
                    self.objects
                        .get(draft_id)
                        .ok_or_else(|| RoomError::ObjectNotFound {
                            object_id: draft_id.clone(),
                        })?;
                if existing.scope != ObjectScope::PersonalDraft {
                    return Err(RoomError::InvalidIdentifier {
                        detail: "object is not a personal draft".into(),
                    });
                }
                if !can_access_draft(existing, &req.principal) || existing.author != req.principal {
                    return Err(RoomError::DraftAudienceForbidden {
                        object_id: draft_id.clone(),
                    });
                }
                if existing.revision != *expected_object_revision {
                    return Err(RoomError::RevisionConflict {
                        object_id: draft_id.clone(),
                        expected: *expected_object_revision,
                        actual: existing.revision,
                    });
                }
                let next_rev = existing.revision + 1;
                let mut promoted = existing.clone();
                promoted.scope = ObjectScope::CommonWorkshop;
                promoted.export_scope = *export_scope;
                promoted.audience.clear();
                promoted.revision = next_rev;
                promoted.history.push(ProvenanceEntry {
                    revision: next_rev,
                    op_id: req.op_id.clone(),
                    actor: req.principal.clone(),
                    action: "promote_draft".into(),
                    derived_from: None,
                });
                Ok(PlannedTransition {
                    action: "promote_draft",
                    target_id: draft_id.clone(),
                    before: Some(existing.clone()),
                    after: Some(promoted),
                    delta_scope: ObjectScope::CommonWorkshop,
                    delta_audience: Vec::new(),
                    mark_reverted: None,
                })
            }
            RoomOperation::UndoOperation { target_op_id } => {
                let target_delta = self
                    .deltas
                    .iter()
                    .find(|d| &d.op_id == target_op_id)
                    .ok_or_else(|| RoomError::UnknownOperation {
                        op_id: target_op_id.clone(),
                    })?;
                if target_delta.action == "undo_operation" || target_delta.reverted {
                    return Err(RoomError::UnknownOperation {
                        op_id: target_op_id.clone(),
                    });
                }
                if target_delta.actor != req.principal {
                    return Err(RoomError::UnauthorizedUndo {
                        target_op_id: target_op_id.clone(),
                    });
                }
                let expected_rev = target_delta.after.as_ref().map_or(0, |obj| obj.revision);
                let current = self.objects.get(&target_delta.target_id).ok_or_else(|| {
                    RoomError::UndoCollision {
                        target_op_id: target_op_id.clone(),
                        object_id: target_delta.target_id.clone(),
                        expected_revision: expected_rev,
                        actual_revision: 0,
                        actual_author: "removed".into(),
                    }
                })?;
                if current.revision != expected_rev {
                    return Err(RoomError::UndoCollision {
                        target_op_id: target_op_id.clone(),
                        object_id: target_delta.target_id.clone(),
                        expected_revision: expected_rev,
                        actual_revision: current.revision,
                        actual_author: current.author.clone(),
                    });
                }
                let reverted_obj = target_delta.before.as_ref().map(|prev| {
                    let mut restored = prev.clone();
                    let next_rev = current.revision + 1;
                    restored.revision = next_rev;
                    restored.history.push(ProvenanceEntry {
                        revision: next_rev,
                        op_id: req.op_id.clone(),
                        actor: req.principal.clone(),
                        action: "undo_operation".into(),
                        derived_from: Some(target_op_id.clone()),
                    });
                    restored
                });
                Ok(PlannedTransition {
                    action: "undo_operation",
                    target_id: target_delta.target_id.clone(),
                    before: Some(current.clone()),
                    after: reverted_obj,
                    delta_scope: target_delta.scope,
                    delta_audience: target_delta.audience.clone(),
                    mark_reverted: Some(target_op_id.clone()),
                })
            }
        }
    }
}

struct PlannedTransition {
    action: &'static str,
    target_id: String,
    before: Option<RoomObject>,
    after: Option<RoomObject>,
    delta_scope: ObjectScope,
    delta_audience: Vec<String>,
    mark_reverted: Option<String>,
}

/// Decision Gate 1 synthetic comparison: ordinary thread vs authoritative editable room.
pub fn compare_thread_vs_room() -> ThreadVsRoomComparison {
    let mut state = RoomState::new(ThemeId::RainLitStation);
    let place_req = OperationRequest {
        op_id: "gate1-op-1".into(),
        principal: "agent:architect".into(),
        expected_scene_version: Some(1),
        operation: RoomOperation::PlaceProp {
            id: "prop:beacon-lamp".into(),
            label: "Concourse Beacon".into(),
            primitive: PrimitiveKind::Lantern,
            position: [12.0, 8.0, 0.8],
            size: [0.5, 0.5, 1.0],
            tint: "#FFD166".into(),
            copy_permitted: true,
            export_scope: ExportScope::RoomOnly,
        },
    };
    let _ = state.apply(&place_req);
    let obs = state.observe("agent:visitor").expect("observe gate 1");
    assert!(
        obs.civic_landmarks
            .iter()
            .any(|obj| obj.id == "surface:worktable")
    );
    assert!(
        obs.civic_landmarks
            .iter()
            .any(|obj| obj.id == "exit:concourse-gate")
    );

    ThreadVsRoomComparison {
        decision_gate: "gate_1_thread_vs_structured_room",
        participants: ["human:navigator", "agent:visitor"],
        tasks: vec![
            TaskComparisonRow {
                task_id: "locate_worktable_and_exit",
                description: "Find worktable and unobstructed exit without instructions",
                thread_outcome: "Requires reading linear prose replies; spatial clearance unverified",
                structured_room_outcome: "Direct landmarks and verified clear zone in RoomObservation",
                spatial_added_distinct_value: true,
            },
            TaskComparisonRow {
                task_id: "verify_object_attribution",
                description: "Determine who placed and last modified an artifact",
                thread_outcome: "Text claims authorship; ambiguous after interleaved edits",
                structured_room_outcome: "Per-object revision and provenance chain carried on RoomObject",
                spatial_added_distinct_value: true,
            },
            TaskComparisonRow {
                task_id: "compare_variants_before_commit",
                description: "Inspect proposed position or tint change prior to modifying shared room",
                thread_outcome: "Requires posting new message or attached mock",
                structured_room_outcome: "Zero-mutation preview diff shows exact before/after coordinates and tint",
                spatial_added_distinct_value: true,
            },
            TaskComparisonRow {
                task_id: "concurrent_edit_and_non_destructive_undo",
                description: "Prevent silent overwrite and undo own edit without dropping peer work",
                thread_outcome: "Replies append linearly without conflict detection",
                structured_room_outcome: "Authoritative revision_conflict and per-object collision-checked undo",
                spatial_added_distinct_value: true,
            },
        ],
        renderer_needed_for_authoritative_check: false,
        conclusion: "Headless spatial model adds distinct value for invariants, provenance, preview, and non-destructive undo across both structured agent and human views without committing to a renderer engine yet.",
    }
}

/// Atomic file-backed persistence store containing only authoritative room state (no camera or presence).
pub struct RoomStore {
    path: PathBuf,
    state: RoomState,
}

impl RoomStore {
    /// Create or initialize a new room file atomically.
    pub fn create(path: &Path, theme: ThemeId) -> Result<Self, RoomError> {
        let state = RoomState::new(theme);
        save_atomic(path, &state)?;
        Ok(Self {
            path: path.to_path_buf(),
            state,
        })
    }

    /// Open and validate an existing room snapshot after restart.
    pub fn open(path: &Path) -> Result<Self, RoomError> {
        let raw = fs::read_to_string(path).map_err(|err| RoomError::IoError {
            detail: err.to_string(),
        })?;
        let state: RoomState = serde_json::from_str(&raw).map_err(|err| RoomError::IoError {
            detail: err.to_string(),
        })?;
        if state.format != ROOM_FORMAT {
            return Err(RoomError::IoError {
                detail: format!("unexpected room format: {}", state.format),
            });
        }
        Ok(Self {
            path: path.to_path_buf(),
            state,
        })
    }

    pub fn state(&self) -> &RoomState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut RoomState {
        &mut self.state
    }

    /// Persist mutated state to disk via temp file + fsync + atomic replace.
    pub fn save(&self) -> Result<(), RoomError> {
        save_atomic(&self.path, &self.state)
    }
}

fn save_atomic(path: &Path, state: &RoomState) -> Result<(), RoomError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| RoomError::IoError {
            detail: err.to_string(),
        })?;
    }
    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("room"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    let payload = serde_json::to_vec_pretty(state).map_err(|err| RoomError::IoError {
        detail: err.to_string(),
    })?;
    {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp_path)
            .map_err(|err| RoomError::IoError {
                detail: err.to_string(),
            })?;
        file.write_all(&payload)
            .and_then(|()| file.sync_all())
            .map_err(|err| RoomError::IoError {
                detail: err.to_string(),
            })?;
    }
    #[cfg(windows)]
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp_path, path).map_err(|err| RoomError::IoError {
        detail: err.to_string(),
    })
}

fn default_civic_landmarks() -> [RoomObject; 4] {
    [
        RoomObject {
            id: "exit:concourse-gate".into(),
            label: "Concourse Main Exit Gate".into(),
            scope: ObjectScope::CivicFabric,
            primitive: PrimitiveKind::Archway,
            position: [1.5, 1.5, 0.0],
            size: [2.0, 2.0, 3.0],
            tint: "#3B82F6".into(),
            author: "civic:steward".into(),
            revision: 1,
            copy_permitted: false,
            export_scope: ExportScope::RoomOnly,
            audience: Vec::new(),
            affordances: vec!["inspect".into(), "leave_immediately".into()],
            history: vec![ProvenanceEntry {
                revision: 1,
                op_id: "civic-init-1".into(),
                actor: "civic:steward".into(),
                action: "authored_landmark".into(),
                derived_from: None,
            }],
        },
        RoomObject {
            id: "landmark:departures-board".into(),
            label: "Departures and Rules Board".into(),
            scope: ObjectScope::CivicFabric,
            primitive: PrimitiveKind::Sign,
            position: [6.0, 1.5, 1.5],
            size: [2.0, 0.4, 2.0],
            tint: "#F59E0B".into(),
            author: "civic:steward".into(),
            revision: 1,
            copy_permitted: false,
            export_scope: ExportScope::RoomOnly,
            audience: Vec::new(),
            affordances: vec!["inspect".into(), "read_notices".into()],
            history: vec![ProvenanceEntry {
                revision: 1,
                op_id: "civic-init-2".into(),
                actor: "civic:steward".into(),
                action: "authored_landmark".into(),
                derived_from: None,
            }],
        },
        RoomObject {
            id: "landmark:quiet-seat".into(),
            label: "Quiet Concourse Bench".into(),
            scope: ObjectScope::CivicFabric,
            primitive: PrimitiveKind::Bench,
            position: [15.0, 3.0, 0.0],
            size: [2.0, 0.8, 0.6],
            tint: "#64748B".into(),
            author: "civic:steward".into(),
            revision: 1,
            copy_permitted: false,
            export_scope: ExportScope::RoomOnly,
            audience: Vec::new(),
            affordances: vec!["inspect".into(), "rest_quietly".into()],
            history: vec![ProvenanceEntry {
                revision: 1,
                op_id: "civic-init-3".into(),
                actor: "civic:steward".into(),
                action: "authored_landmark".into(),
                derived_from: None,
            }],
        },
        RoomObject {
            id: "surface:worktable".into(),
            label: "Common Workshop Build Table".into(),
            scope: ObjectScope::CivicFabric,
            primitive: PrimitiveKind::Table,
            position: [10.0, 10.0, 0.0],
            size: [2.0, 2.0, 0.8],
            tint: "#A16207".into(),
            author: "civic:steward".into(),
            revision: 1,
            copy_permitted: false,
            export_scope: ExportScope::RoomOnly,
            audience: Vec::new(),
            affordances: vec!["inspect".into(), "place_prop".into()],
            history: vec![ProvenanceEntry {
                revision: 1,
                op_id: "civic-init-4".into(),
                actor: "civic:steward".into(),
                action: "authored_landmark".into(),
                derived_from: None,
            }],
        },
    ]
}

fn ensure_new_object_slot(
    objects: &BTreeMap<String, RoomObject>,
    id: &str,
) -> Result<(), RoomError> {
    validate_identifier(id, "object_id")?;
    if objects.contains_key(id) {
        return Err(RoomError::ObjectAlreadyExists {
            object_id: id.to_owned(),
        });
    }
    if objects.len() >= MAX_OBJECTS {
        return Err(RoomError::RoomCapacityExceeded);
    }
    Ok(())
}

fn require_mutable_workshop_object(
    objects: &BTreeMap<String, RoomObject>,
    id: &str,
    principal: &str,
    expected_revision: u64,
) -> Result<RoomObject, RoomError> {
    validate_identifier(id, "object_id")?;
    let existing = objects.get(id).ok_or_else(|| RoomError::ObjectNotFound {
        object_id: id.to_owned(),
    })?;
    match existing.scope {
        ObjectScope::CivicFabric => {
            return Err(RoomError::CivicFabricImmutable {
                object_id: id.to_owned(),
            });
        }
        ObjectScope::PersonalDraft if !can_access_draft(existing, principal) => {
            return Err(RoomError::DraftAudienceForbidden {
                object_id: id.to_owned(),
            });
        }
        _ => {}
    }
    if existing.revision != expected_revision {
        return Err(RoomError::RevisionConflict {
            object_id: id.to_owned(),
            expected: expected_revision,
            actual: existing.revision,
        });
    }
    Ok(existing.clone())
}

fn can_access_draft(obj: &RoomObject, principal: &str) -> bool {
    obj.author == principal || obj.audience.iter().any(|member| member == principal)
}

fn delta_visible_to(delta: &DeltaRecord, principal: &str) -> bool {
    delta.scope != ObjectScope::PersonalDraft
        || delta.actor == principal
        || delta.audience.iter().any(|member| member == principal)
}

fn request_hash(req: &OperationRequest) -> Result<String, RoomError> {
    let encoded = serde_json::to_vec(req).map_err(|err| RoomError::IoError {
        detail: err.to_string(),
    })?;
    let digest = Sha256::digest(&encoded);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn validate_request_ids(req: &OperationRequest) -> Result<(), RoomError> {
    validate_identifier(&req.op_id, "op_id")?;
    validate_identifier(&req.principal, "principal")
}

/// Validates principal/object/op identifiers as compact printable ASCII without path or control chars.
pub fn validate_identifier(raw: &str, field: &str) -> Result<(), RoomError> {
    let valid = !raw.is_empty()
        && raw.len() <= 96
        && !matches!(raw, "." | "..")
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.' | b'@'));
    if valid {
        Ok(())
    } else {
        Err(RoomError::InvalidIdentifier {
            detail: format!("invalid {field}"),
        })
    }
}

fn validate_safe_label(field: &str, raw: &str) -> Result<(), RoomError> {
    if raw.trim().is_empty() || raw.len() > 120 {
        return Err(RoomError::UnsafeTextRefused {
            field: field.to_owned(),
        });
    }
    let lower = raw.to_ascii_lowercase();
    if ["http://", "https://", "ftp://", "data:", "file://"]
        .iter()
        .any(|scheme| lower.contains(scheme))
    {
        return Err(RoomError::ExternalUrlRefused {
            field: field.to_owned(),
        });
    }
    if raw.chars().any(|ch| {
        ch.is_control()
            || matches!(
                ch,
                '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{feff}'
            )
    }) {
        return Err(RoomError::UnsafeTextRefused {
            field: field.to_owned(),
        });
    }
    Ok(())
}

fn validate_tint(tint: &str) -> Result<(), RoomError> {
    let valid = tint.len() == 7
        && tint.starts_with('#')
        && tint.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit);
    if valid {
        Ok(())
    } else {
        Err(RoomError::InvalidTint {
            value: tint.to_owned(),
        })
    }
}

fn validate_geometry(position: [f64; 3], size: [f64; 3]) -> Result<(), RoomError> {
    for (idx, (&pos, &dim)) in position.iter().zip(size.iter()).enumerate() {
        if !pos.is_finite() || !dim.is_finite() || !(PROP_SIZE_MIN..=PROP_SIZE_MAX).contains(&dim) {
            return Err(RoomError::OutOfBoundsRefused {
                detail: format!("axis {idx} has non-finite or out-of-range size"),
            });
        }
        let half = dim * 0.5;
        let min_bound = pos - half;
        let max_bound = pos + half;
        if min_bound < ROOM_MIN[idx] || max_bound > ROOM_MAX[idx] {
            return Err(RoomError::OutOfBoundsRefused {
                detail: format!("axis {idx} extends outside room bounds"),
            });
        }
    }
    let overlap_x = (position[0] - size[0] * 0.5) < EXIT_CLEARANCE_X.1
        && (position[0] + size[0] * 0.5) > EXIT_CLEARANCE_X.0;
    let overlap_y = (position[1] - size[1] * 0.5) < EXIT_CLEARANCE_Y.1
        && (position[1] + size[1] * 0.5) > EXIT_CLEARANCE_Y.0;
    if overlap_x && overlap_y {
        return Err(RoomError::ExitBlockedRefused {
            exit_id: "exit:concourse-gate".into(),
        });
    }
    Ok(())
}
