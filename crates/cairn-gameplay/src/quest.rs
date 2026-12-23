//! Quest and objective state machine with prerequisite dependencies,
//! progress counters, and completion events/callbacks.
//!
//! All state types and emitted [`QuestEvent`] values derive `Serialize` and
//! `Deserialize` so quest logs can be persisted directly inside save files.
//! Runtime listeners registered via [`QuestLog::on_event`] are skipped during
//! serialization and invoked synchronously whenever transitions emit events.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Unique identifier for a quest.
pub type QuestId = String;

/// Unique identifier for an objective within a quest.
pub type ObjectiveId = String;

/// Lifecycle state of a [`Quest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum QuestState {
    /// Waiting for one or more prerequisite quests to complete.
    #[default]
    Locked,
    /// Prerequisites are satisfied and the quest may be started.
    Available,
    /// Currently in progress.
    Active,
    /// Finished successfully.
    Completed,
    /// Failed before completion.
    Failed,
}

impl QuestState {
    /// Returns `true` if the quest is in a terminal state (`Completed` or `Failed`).
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }

    /// Returns `true` if the quest is currently active.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active)
    }
}

/// Lifecycle state of an [`Objective`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ObjectiveState {
    /// Waiting for the parent quest to start or for prerequisite objectives.
    #[default]
    Locked,
    /// Currently tracking progress.
    Active,
    /// Progress reached the target count.
    Completed,
    /// Failed before completion.
    Failed,
}

impl ObjectiveState {
    /// Returns `true` if the objective is in a terminal state (`Completed` or `Failed`).
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }
}

/// A single trackable goal inside a [`Quest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Objective {
    /// Identifier unique within its parent quest.
    pub id: ObjectiveId,
    /// Short display title.
    pub title: String,
    /// Optional longer description.
    pub description: String,
    /// Current progress count (`0..=target`).
    pub current: u32,
    /// Target progress count required to complete this objective.
    pub target: u32,
    /// Optional objectives do not block quest completion and failing them
    /// does not fail the parent quest.
    pub optional: bool,
    /// Hidden objectives can be kept out of the UI until unlocked or revealed.
    pub hidden: bool,
    /// IDs of objectives within the same quest that must complete before
    /// this objective becomes [`ObjectiveState::Active`].
    pub prerequisites: Vec<ObjectiveId>,
    /// Current lifecycle state.
    pub state: ObjectiveState,
}

impl Objective {
    /// Creates a new locked, required objective with `current = 0`.
    pub fn new(id: impl Into<ObjectiveId>, title: impl Into<String>, target: u32) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: String::new(),
            current: 0,
            target,
            optional: false,
            hidden: false,
            prerequisites: Vec::new(),
            state: ObjectiveState::Locked,
        }
    }

    /// Sets the objective description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Marks the objective as optional or required.
    #[must_use]
    pub const fn with_optional(mut self, optional: bool) -> Self {
        self.optional = optional;
        self
    }

    /// Marks the objective as hidden or visible.
    #[must_use]
    pub const fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// Adds a single prerequisite objective ID.
    #[must_use]
    pub fn with_prerequisite(mut self, objective_id: impl Into<ObjectiveId>) -> Self {
        let id = objective_id.into();
        if !self.prerequisites.contains(&id) {
            self.prerequisites.push(id);
        }
        self
    }

    /// Adds multiple prerequisite objective IDs.
    #[must_use]
    pub fn with_prerequisites<I, S>(mut self, ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<ObjectiveId>,
    {
        for id in ids {
            let id = id.into();
            if !self.prerequisites.contains(&id) {
                self.prerequisites.push(id);
            }
        }
        self
    }

    /// Returns normalized progress in `0.0..=1.0`.
    ///
    /// Returns `1.0` when `target == 0`.
    #[must_use]
    pub fn progress_ratio(&self) -> f32 {
        if self.target == 0 {
            1.0
        } else {
            (self.current as f32 / self.target as f32).clamp(0.0, 1.0)
        }
    }

    /// Returns `true` if this objective has completed.
    #[must_use]
    pub const fn is_completed(&self) -> bool {
        matches!(self.state, ObjectiveState::Completed)
    }
}

/// Optional rewards metadata attached to a [`Quest`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct QuestReward {
    /// Experience points granted on completion.
    pub xp: u32,
    /// Currency granted on completion.
    pub currency: u32,
    /// Item identifiers granted on completion.
    pub items: Vec<String>,
    /// World or narrative flags to set on completion.
    pub flags: Vec<String>,
}

/// A quest definition paired with its live state and objective progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quest {
    /// Globally unique quest identifier.
    pub id: QuestId,
    /// Short display title.
    pub title: String,
    /// Optional longer description.
    pub description: String,
    /// Quest IDs that must be [`QuestState::Completed`] before this quest unlocks.
    pub prerequisites: Vec<QuestId>,
    /// Ordered list of objectives belonging to this quest.
    pub objectives: Vec<Objective>,
    /// Rewards granted upon completion.
    pub reward: QuestReward,
    /// Whether this quest may be reset and replayed after completion.
    pub repeatable: bool,
    /// Current lifecycle state.
    pub state: QuestState,
    /// Number of times this quest has been completed.
    pub completion_count: u32,
}

impl Quest {
    /// Creates a new locked quest with no prerequisites or objectives.
    pub fn new(id: impl Into<QuestId>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: String::new(),
            prerequisites: Vec::new(),
            objectives: Vec::new(),
            reward: QuestReward::default(),
            repeatable: false,
            state: QuestState::Locked,
            completion_count: 0,
        }
    }

    /// Sets the quest description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Adds a single prerequisite quest ID.
    #[must_use]
    pub fn with_prerequisite(mut self, quest_id: impl Into<QuestId>) -> Self {
        let id = quest_id.into();
        if !self.prerequisites.contains(&id) {
            self.prerequisites.push(id);
        }
        self
    }

    /// Adds multiple prerequisite quest IDs.
    #[must_use]
    pub fn with_prerequisites<I, S>(mut self, ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<QuestId>,
    {
        for id in ids {
            let id = id.into();
            if !self.prerequisites.contains(&id) {
                self.prerequisites.push(id);
            }
        }
        self
    }

    /// Appends an objective to the quest.
    #[must_use]
    pub fn with_objective(mut self, objective: Objective) -> Self {
        self.objectives.push(objective);
        self
    }

    /// Sets the quest reward metadata.
    #[must_use]
    pub fn with_reward(mut self, reward: QuestReward) -> Self {
        self.reward = reward;
        self
    }

    /// Marks the quest as repeatable or one-shot.
    #[must_use]
    pub const fn with_repeatable(mut self, repeatable: bool) -> Self {
        self.repeatable = repeatable;
        self
    }

    /// Looks up an objective by ID.
    #[must_use]
    pub fn objective(&self, id: &str) -> Option<&Objective> {
        self.objectives.iter().find(|o| o.id == id)
    }

    /// Returns `(completed_required, total_required)` objective counts.
    #[must_use]
    pub fn required_progress(&self) -> (u32, u32) {
        let mut completed = 0u32;
        let mut total = 0u32;
        for obj in &self.objectives {
            if !obj.optional {
                total = total.saturating_add(1);
                if obj.is_completed() {
                    completed = completed.saturating_add(1);
                }
            }
        }
        (completed, total)
    }

    /// Returns average progress in `0.0..=1.0` across required objectives.
    ///
    /// If there are no required objectives, returns `1.0` when completed and `0.0` otherwise.
    #[must_use]
    pub fn progress_ratio(&self) -> f32 {
        let mut sum = 0.0f32;
        let mut count = 0u32;
        for obj in &self.objectives {
            if !obj.optional {
                sum += obj.progress_ratio();
                count = count.saturating_add(1);
            }
        }
        if count == 0 {
            if self.state == QuestState::Completed {
                1.0
            } else {
                0.0
            }
        } else {
            (sum / count as f32).clamp(0.0, 1.0)
        }
    }

    /// Returns `true` if every required objective is completed.
    #[must_use]
    pub fn all_required_objectives_completed(&self) -> bool {
        self.objectives
            .iter()
            .filter(|o| !o.optional)
            .all(Objective::is_completed)
    }

    fn has_required_objectives(&self) -> bool {
        self.objectives.iter().any(|o| !o.optional)
    }

    fn objective_prerequisites_met(&self, objective: &Objective) -> bool {
        objective.prerequisites.iter().all(|prereq_id| {
            self.objectives
                .iter()
                .find(|o| &o.id == prereq_id)
                .is_some_and(Objective::is_completed)
        })
    }
}

/// Serializable domain event emitted on quest and objective state transitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestEvent {
    /// A quest transitioned from `Locked` to `Available`.
    QuestUnlocked { quest_id: QuestId },
    /// A quest transitioned from `Available` to `Active`.
    QuestStarted { quest_id: QuestId },
    /// A quest transitioned to `Completed`.
    QuestCompleted {
        quest_id: QuestId,
        completion_count: u32,
    },
    /// A quest transitioned to `Failed`.
    QuestFailed { quest_id: QuestId },
    /// A repeatable or failed quest was reset.
    QuestReset { quest_id: QuestId },
    /// An objective transitioned from `Locked` to `Active`.
    ObjectiveUnlocked {
        quest_id: QuestId,
        objective_id: ObjectiveId,
    },
    /// An active objective's progress counter changed.
    ObjectiveProgressed {
        quest_id: QuestId,
        objective_id: ObjectiveId,
        current: u32,
        target: u32,
    },
    /// An objective reached its target and transitioned to `Completed`.
    ObjectiveCompleted {
        quest_id: QuestId,
        objective_id: ObjectiveId,
    },
    /// An objective transitioned to `Failed`.
    ObjectiveFailed {
        quest_id: QuestId,
        objective_id: ObjectiveId,
    },
}

/// Errors produced by [`QuestLog`] validation and state transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestError {
    /// A quest with this ID already exists.
    DuplicateQuest(QuestId),
    /// Two objectives in the same quest share an ID.
    DuplicateObjective {
        quest_id: QuestId,
        objective_id: ObjectiveId,
    },
    /// The referenced quest was not found.
    QuestNotFound(QuestId),
    /// The referenced objective was not found in the quest.
    ObjectiveNotFound {
        quest_id: QuestId,
        objective_id: ObjectiveId,
    },
    /// A quest references a prerequisite quest ID that is missing from the log.
    MissingPrerequisite {
        quest_id: QuestId,
        prerequisite: QuestId,
    },
    /// An objective references a prerequisite objective ID not in the same quest.
    MissingObjectivePrerequisite {
        quest_id: QuestId,
        objective_id: ObjectiveId,
        prerequisite: ObjectiveId,
    },
    /// A cycle exists in the quest prerequisite graph.
    CyclicDependency { quest_id: QuestId },
    /// A cycle exists in an objective prerequisite graph within a quest.
    CyclicObjectiveDependency {
        quest_id: QuestId,
        objective_id: ObjectiveId,
    },
    /// The requested quest state transition is invalid from the current state.
    InvalidTransition {
        quest_id: QuestId,
        from: QuestState,
        to: QuestState,
    },
    /// Tried to reset a completed quest that is not marked repeatable.
    QuestNotRepeatable(QuestId),
    /// Tried to mutate an objective that is not currently active.
    ObjectiveNotActive {
        quest_id: QuestId,
        objective_id: ObjectiveId,
        state: ObjectiveState,
    },
}

impl fmt::Display for QuestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateQuest(id) => write!(f, "duplicate quest id: {id}"),
            Self::DuplicateObjective {
                quest_id,
                objective_id,
            } => write!(
                f,
                "duplicate objective id '{objective_id}' in quest '{quest_id}'"
            ),
            Self::QuestNotFound(id) => write!(f, "quest not found: {id}"),
            Self::ObjectiveNotFound {
                quest_id,
                objective_id,
            } => write!(
                f,
                "objective '{objective_id}' not found in quest '{quest_id}'"
            ),
            Self::MissingPrerequisite {
                quest_id,
                prerequisite,
            } => write!(
                f,
                "quest '{quest_id}' references missing prerequisite '{prerequisite}'"
            ),
            Self::MissingObjectivePrerequisite {
                quest_id,
                objective_id,
                prerequisite,
            } => write!(
                f,
                "objective '{objective_id}' in quest '{quest_id}' references missing prerequisite '{prerequisite}'"
            ),
            Self::CyclicDependency { quest_id } => {
                write!(f, "cyclic quest dependency involving '{quest_id}'")
            }
            Self::CyclicObjectiveDependency {
                quest_id,
                objective_id,
            } => write!(
                f,
                "cyclic objective dependency involving '{objective_id}' in quest '{quest_id}'"
            ),
            Self::InvalidTransition { quest_id, from, to } => write!(
                f,
                "invalid quest transition for '{quest_id}': {from:?} -> {to:?}"
            ),
            Self::QuestNotRepeatable(id) => write!(f, "quest '{id}' is not repeatable"),
            Self::ObjectiveNotActive {
                quest_id,
                objective_id,
                state,
            } => write!(
                f,
                "objective '{objective_id}' in quest '{quest_id}' is not active (state: {state:?})"
            ),
        }
    }
}

impl std::error::Error for QuestError {}

type EventCallback = Box<dyn FnMut(&QuestEvent) + Send + 'static>;

#[derive(Default)]
struct ListenerList(Vec<EventCallback>);

impl fmt::Debug for ListenerList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ListenerList").field(&self.0.len()).finish()
    }
}

/// Manages a collection of quests, prerequisite resolution, progress tracking,
/// and completion event dispatch.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct QuestLog {
    quests: BTreeMap<QuestId, Quest>,
    pending_events: Vec<QuestEvent>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    applied_objective_events: BTreeSet<(QuestId, ObjectiveId, String)>,
    #[serde(skip)]
    listeners: ListenerList,
}

impl QuestLog {
    /// Creates an empty quest log.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a callback invoked synchronously whenever a [`QuestEvent`] is emitted.
    ///
    /// Registered callbacks are skipped during serialization.
    pub fn on_event<F>(&mut self, callback: F)
    where
        F: FnMut(&QuestEvent) + Send + 'static,
    {
        self.listeners.0.push(Box::new(callback));
    }

    /// Removes all registered event callbacks.
    pub fn clear_listeners(&mut self) {
        self.listeners.0.clear();
    }

    /// Returns a slice of queued events that have not yet been drained.
    #[must_use]
    pub fn events(&self) -> &[QuestEvent] {
        &self.pending_events
    }

    /// Drains and returns all queued events in emission order.
    pub fn drain_events(&mut self) -> Vec<QuestEvent> {
        std::mem::take(&mut self.pending_events)
    }

    /// Adds a quest to the log.
    ///
    /// Validates duplicate IDs and the quest's internal objective dependency
    /// graph immediately. Quest-level prerequisites may be added out of order;
    /// call [`QuestLog::validate_graph`] after loading all quests to detect
    /// missing cross-quest prerequisites or cycles.
    pub fn add_quest(&mut self, mut quest: Quest) -> Result<(), QuestError> {
        if self.quests.contains_key(&quest.id) {
            return Err(QuestError::DuplicateQuest(quest.id));
        }
        validate_objectives(&quest)?;

        let unlocked = self.are_prerequisites_completed(&quest.prerequisites);
        if quest.state == QuestState::Locked && unlocked {
            quest.state = QuestState::Available;
        }
        let quest_id = quest.id.clone();
        let should_emit_unlock = quest.state == QuestState::Available;
        self.quests.insert(quest_id.clone(), quest);

        if should_emit_unlock {
            self.emit(QuestEvent::QuestUnlocked { quest_id });
        }
        Ok(())
    }

    /// Validates that all quest prerequisites exist and form an acyclic graph.
    pub fn validate_graph(&self) -> Result<(), QuestError> {
        for quest in self.quests.values() {
            for prereq in &quest.prerequisites {
                if !self.quests.contains_key(prereq) {
                    return Err(QuestError::MissingPrerequisite {
                        quest_id: quest.id.clone(),
                        prerequisite: prereq.clone(),
                    });
                }
            }
        }

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Visit {
            Visiting,
            Done,
        }

        fn dfs(
            id: &str,
            quests: &BTreeMap<QuestId, Quest>,
            state: &mut BTreeMap<String, Visit>,
        ) -> Result<(), QuestError> {
            match state.get(id).copied() {
                Some(Visit::Visiting) => {
                    return Err(QuestError::CyclicDependency {
                        quest_id: id.to_owned(),
                    });
                }
                Some(Visit::Done) => return Ok(()),
                None => {}
            }
            state.insert(id.to_owned(), Visit::Visiting);
            if let Some(quest) = quests.get(id) {
                for prereq in &quest.prerequisites {
                    dfs(prereq, quests, state)?;
                }
            }
            state.insert(id.to_owned(), Visit::Done);
            Ok(())
        }

        let mut visit_state = BTreeMap::new();
        for id in self.quests.keys() {
            dfs(id, &self.quests, &mut visit_state)?;
        }
        Ok(())
    }

    /// Returns a quest by ID.
    #[must_use]
    pub fn get(&self, quest_id: &str) -> Option<&Quest> {
        self.quests.get(quest_id)
    }

    /// Returns the total number of quests in the log.
    #[must_use]
    pub fn len(&self) -> usize {
        self.quests.len()
    }

    /// Returns `true` if the log contains no quests.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.quests.is_empty()
    }

    /// Iterates over all quests in deterministic ID order.
    pub fn iter(&self) -> impl Iterator<Item = &Quest> {
        self.quests.values()
    }

    /// Returns all quests currently in `state`, ordered by ID.
    #[must_use]
    pub fn quests_by_state(&self, state: QuestState) -> Vec<&Quest> {
        self.quests.values().filter(|q| q.state == state).collect()
    }

    /// Returns whether the quest exists, is available, and currently meets its prerequisites.
    #[must_use]
    pub fn can_start_quest(&self, quest_id: &str) -> bool {
        self.get(quest_id).is_some_and(|quest| {
            quest.state == QuestState::Available
                && self.are_prerequisites_completed(&quest.prerequisites)
        })
    }

    /// Transitions an `Available` quest to `Active` and unlocks any ready objectives.
    ///
    /// Returns the events emitted by this call (which are also queued and sent
    /// to registered listeners).
    pub fn start_quest(&mut self, quest_id: &str) -> Result<Vec<QuestEvent>, QuestError> {
        if !self.can_start_quest(quest_id) {
            let quest = self
                .get(quest_id)
                .ok_or_else(|| QuestError::QuestNotFound(quest_id.to_owned()))?;
            return Err(QuestError::InvalidTransition {
                quest_id: quest_id.to_owned(),
                from: quest.state,
                to: QuestState::Active,
            });
        }

        let mut emitted = Vec::new();
        if let Some(quest) = self.quests.get_mut(quest_id) {
            quest.state = QuestState::Active;
            emitted.push(QuestEvent::QuestStarted {
                quest_id: quest.id.clone(),
            });
            unlock_and_auto_complete_objectives(quest, &mut emitted);
            if quest.has_required_objectives() && quest.all_required_objectives_completed() {
                mark_quest_completed(quest, &mut emitted);
            }
        }

        self.refresh_availability(&mut emitted);
        self.dispatch_all(&emitted);
        Ok(emitted)
    }

    /// Adds `delta` to an active objective's progress counter (saturating and
    /// clamped to `target`), unlocking dependents and completing the quest when
    /// all required objectives finish.
    pub fn advance_objective(
        &mut self,
        quest_id: &str,
        objective_id: &str,
        delta: u32,
    ) -> Result<Vec<QuestEvent>, QuestError> {
        let current = self.active_objective_current(quest_id, objective_id)?;
        let next = current.saturating_add(delta);
        Ok(self.set_active_objective_progress(quest_id, objective_id, next))
    }

    /// Applies a gameplay event's progress once for this quest and objective.
    ///
    /// Reusing a successfully applied event ID returns an empty event list, even
    /// after a save/load or quest reset. Use a fresh ID for each distinct occurrence.
    /// Rejected updates leave the ID available for a later retry.
    pub fn advance_objective_once(
        &mut self,
        quest_id: &str,
        objective_id: &str,
        event_id: &str,
        delta: u32,
    ) -> Result<Vec<QuestEvent>, QuestError> {
        let key = (
            quest_id.to_owned(),
            objective_id.to_owned(),
            event_id.to_owned(),
        );
        if self.applied_objective_events.contains(&key) {
            return Ok(Vec::new());
        }

        let current = self.active_objective_current(quest_id, objective_id)?;
        self.applied_objective_events.insert(key);
        Ok(self.set_active_objective_progress(
            quest_id,
            objective_id,
            current.saturating_add(delta),
        ))
    }

    /// Sets an active objective's progress counter (clamped to `target`),
    /// unlocking dependents and completing the quest when all required
    /// objectives finish.
    pub fn set_objective_progress(
        &mut self,
        quest_id: &str,
        objective_id: &str,
        value: u32,
    ) -> Result<Vec<QuestEvent>, QuestError> {
        self.active_objective_current(quest_id, objective_id)?;
        Ok(self.set_active_objective_progress(quest_id, objective_id, value))
    }

    fn set_active_objective_progress(
        &mut self,
        quest_id: &str,
        objective_id: &str,
        value: u32,
    ) -> Vec<QuestEvent> {
        let mut emitted = Vec::new();
        let mut quest_completed = false;
        if let Some(quest) = self.quests.get_mut(quest_id) {
            if let Some(obj) = quest.objectives.iter_mut().find(|o| o.id == objective_id) {
                let clamped = value.min(obj.target);
                if clamped != obj.current {
                    obj.current = clamped;
                    emitted.push(QuestEvent::ObjectiveProgressed {
                        quest_id: quest.id.clone(),
                        objective_id: obj.id.clone(),
                        current: obj.current,
                        target: obj.target,
                    });
                }
                if obj.current >= obj.target {
                    obj.state = ObjectiveState::Completed;
                    emitted.push(QuestEvent::ObjectiveCompleted {
                        quest_id: quest.id.clone(),
                        objective_id: obj.id.clone(),
                    });
                }
            }
            unlock_and_auto_complete_objectives(quest, &mut emitted);
            if quest.has_required_objectives() && quest.all_required_objectives_completed() {
                mark_quest_completed(quest, &mut emitted);
                quest_completed = true;
            }
        }

        if quest_completed {
            self.refresh_availability(&mut emitted);
        }
        self.dispatch_all(&emitted);
        emitted
    }

    /// Explicitly completes an `Active` quest whose required objectives are all done.
    ///
    /// Useful for quests with zero required objectives (e.g. "report back" triggers).
    pub fn complete_quest(&mut self, quest_id: &str) -> Result<Vec<QuestEvent>, QuestError> {
        let quest = self
            .quests
            .get(quest_id)
            .ok_or_else(|| QuestError::QuestNotFound(quest_id.to_owned()))?;
        if quest.state != QuestState::Active || !quest.all_required_objectives_completed() {
            return Err(QuestError::InvalidTransition {
                quest_id: quest_id.to_owned(),
                from: quest.state,
                to: QuestState::Completed,
            });
        }

        let mut emitted = Vec::new();
        if let Some(quest) = self.quests.get_mut(quest_id) {
            mark_quest_completed(quest, &mut emitted);
        }
        self.refresh_availability(&mut emitted);
        self.dispatch_all(&emitted);
        Ok(emitted)
    }

    /// Marks an active objective as `Failed`.
    ///
    /// Failing a required objective also transitions the parent quest to `Failed`.
    /// Failing an optional objective leaves the quest active.
    pub fn fail_objective(
        &mut self,
        quest_id: &str,
        objective_id: &str,
    ) -> Result<Vec<QuestEvent>, QuestError> {
        let _ = self.active_objective_current(quest_id, objective_id)?;

        let mut emitted = Vec::new();
        if let Some(quest) = self.quests.get_mut(quest_id) {
            let mut fail_parent = false;
            if let Some(obj) = quest.objectives.iter_mut().find(|o| o.id == objective_id) {
                obj.state = ObjectiveState::Failed;
                fail_parent = !obj.optional;
                emitted.push(QuestEvent::ObjectiveFailed {
                    quest_id: quest.id.clone(),
                    objective_id: obj.id.clone(),
                });
            }
            if fail_parent && quest.state == QuestState::Active {
                quest.state = QuestState::Failed;
                emitted.push(QuestEvent::QuestFailed {
                    quest_id: quest.id.clone(),
                });
            }
        }

        self.dispatch_all(&emitted);
        Ok(emitted)
    }

    /// Marks an `Available` or `Active` quest as `Failed`.
    pub fn fail_quest(&mut self, quest_id: &str) -> Result<Vec<QuestEvent>, QuestError> {
        let quest = self
            .quests
            .get_mut(quest_id)
            .ok_or_else(|| QuestError::QuestNotFound(quest_id.to_owned()))?;
        if !matches!(quest.state, QuestState::Available | QuestState::Active) {
            return Err(QuestError::InvalidTransition {
                quest_id: quest_id.to_owned(),
                from: quest.state,
                to: QuestState::Failed,
            });
        }
        quest.state = QuestState::Failed;
        let emitted = vec![QuestEvent::QuestFailed {
            quest_id: quest.id.clone(),
        }];
        self.dispatch_all(&emitted);
        Ok(emitted)
    }

    /// Resets a `Failed` quest (for retry) or a repeatable `Completed` quest.
    pub fn reset_quest(&mut self, quest_id: &str) -> Result<Vec<QuestEvent>, QuestError> {
        let (state, repeatable, prereqs_ok) = match self.quests.get(quest_id) {
            Some(q) => (
                q.state,
                q.repeatable,
                self.are_prerequisites_completed(&q.prerequisites),
            ),
            None => return Err(QuestError::QuestNotFound(quest_id.to_owned())),
        };

        match state {
            QuestState::Completed if !repeatable => {
                return Err(QuestError::QuestNotRepeatable(quest_id.to_owned()));
            }
            QuestState::Completed | QuestState::Failed => {}
            other => {
                return Err(QuestError::InvalidTransition {
                    quest_id: quest_id.to_owned(),
                    from: other,
                    to: if prereqs_ok {
                        QuestState::Available
                    } else {
                        QuestState::Locked
                    },
                });
            }
        }

        let mut emitted = Vec::new();
        if let Some(quest) = self.quests.get_mut(quest_id) {
            for obj in &mut quest.objectives {
                obj.current = 0;
                obj.state = ObjectiveState::Locked;
            }
            quest.state = if prereqs_ok {
                QuestState::Available
            } else {
                QuestState::Locked
            };
            emitted.push(QuestEvent::QuestReset {
                quest_id: quest.id.clone(),
            });
            if prereqs_ok {
                emitted.push(QuestEvent::QuestUnlocked {
                    quest_id: quest.id.clone(),
                });
            }
        }

        self.dispatch_all(&emitted);
        Ok(emitted)
    }

    /// Serializes the quest log (including queued events) to a JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserializes a quest log from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    fn active_objective_current(
        &self,
        quest_id: &str,
        objective_id: &str,
    ) -> Result<u32, QuestError> {
        let quest = self
            .quests
            .get(quest_id)
            .ok_or_else(|| QuestError::QuestNotFound(quest_id.to_owned()))?;
        if quest.state != QuestState::Active {
            return Err(QuestError::InvalidTransition {
                quest_id: quest_id.to_owned(),
                from: quest.state,
                to: QuestState::Active,
            });
        }
        let obj = quest
            .objective(objective_id)
            .ok_or_else(|| QuestError::ObjectiveNotFound {
                quest_id: quest_id.to_owned(),
                objective_id: objective_id.to_owned(),
            })?;
        if obj.state != ObjectiveState::Active {
            return Err(QuestError::ObjectiveNotActive {
                quest_id: quest_id.to_owned(),
                objective_id: objective_id.to_owned(),
                state: obj.state,
            });
        }
        Ok(obj.current)
    }

    fn are_prerequisites_completed(&self, prereqs: &[QuestId]) -> bool {
        prereqs.iter().all(|id| {
            self.quests
                .get(id)
                .is_some_and(|q| q.state == QuestState::Completed)
        })
    }

    fn refresh_availability(&mut self, emitted: &mut Vec<QuestEvent>) {
        let to_unlock: Vec<QuestId> = self
            .quests
            .values()
            .filter(|q| {
                q.state == QuestState::Locked && self.are_prerequisites_completed(&q.prerequisites)
            })
            .map(|q| q.id.clone())
            .collect();

        for id in to_unlock {
            if let Some(q) = self.quests.get_mut(&id) {
                q.state = QuestState::Available;
                emitted.push(QuestEvent::QuestUnlocked { quest_id: id });
            }
        }
    }

    fn emit(&mut self, event: QuestEvent) {
        for listener in &mut self.listeners.0 {
            listener(&event);
        }
        self.pending_events.push(event);
    }

    fn dispatch_all(&mut self, events: &[QuestEvent]) {
        for event in events {
            self.emit(event.clone());
        }
    }
}

fn mark_quest_completed(quest: &mut Quest, emitted: &mut Vec<QuestEvent>) {
    quest.state = QuestState::Completed;
    quest.completion_count = quest.completion_count.saturating_add(1);
    emitted.push(QuestEvent::QuestCompleted {
        quest_id: quest.id.clone(),
        completion_count: quest.completion_count,
    });
}

fn unlock_and_auto_complete_objectives(quest: &mut Quest, emitted: &mut Vec<QuestEvent>) {
    loop {
        let mut changed = false;
        let ready_indices: Vec<usize> = quest
            .objectives
            .iter()
            .enumerate()
            .filter(|(_, obj)| {
                obj.state == ObjectiveState::Locked && quest.objective_prerequisites_met(obj)
            })
            .map(|(i, _)| i)
            .collect();

        for idx in ready_indices {
            changed = true;
            let quest_id = quest.id.clone();
            let obj = &mut quest.objectives[idx];
            obj.state = ObjectiveState::Active;
            emitted.push(QuestEvent::ObjectiveUnlocked {
                quest_id: quest_id.clone(),
                objective_id: obj.id.clone(),
            });
            if obj.current >= obj.target {
                obj.state = ObjectiveState::Completed;
                emitted.push(QuestEvent::ObjectiveCompleted {
                    quest_id,
                    objective_id: obj.id.clone(),
                });
            }
        }

        if !changed {
            break;
        }
    }
}

fn validate_objectives(quest: &Quest) -> Result<(), QuestError> {
    let mut seen = BTreeSet::new();
    for obj in &quest.objectives {
        if !seen.insert(obj.id.as_str()) {
            return Err(QuestError::DuplicateObjective {
                quest_id: quest.id.clone(),
                objective_id: obj.id.clone(),
            });
        }
    }

    for obj in &quest.objectives {
        for prereq in &obj.prerequisites {
            if !seen.contains(prereq.as_str()) {
                return Err(QuestError::MissingObjectivePrerequisite {
                    quest_id: quest.id.clone(),
                    objective_id: obj.id.clone(),
                    prerequisite: prereq.clone(),
                });
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Visit {
        Visiting,
        Done,
    }

    fn dfs<'a>(
        id: &'a str,
        by_id: &BTreeMap<&'a str, &'a Objective>,
        quest_id: &str,
        state: &mut BTreeMap<&'a str, Visit>,
    ) -> Result<(), QuestError> {
        match state.get(id).copied() {
            Some(Visit::Visiting) => {
                return Err(QuestError::CyclicObjectiveDependency {
                    quest_id: quest_id.to_owned(),
                    objective_id: id.to_owned(),
                });
            }
            Some(Visit::Done) => return Ok(()),
            None => {}
        }
        state.insert(id, Visit::Visiting);
        if let Some(obj) = by_id.get(id) {
            for prereq in &obj.prerequisites {
                dfs(prereq.as_str(), by_id, quest_id, state)?;
            }
        }
        state.insert(id, Visit::Done);
        Ok(())
    }

    let by_id: BTreeMap<&str, &Objective> = quest
        .objectives
        .iter()
        .map(|o| (o.id.as_str(), o))
        .collect();
    let mut state = BTreeMap::new();
    for obj in &quest.objectives {
        dfs(obj.id.as_str(), &by_id, &quest.id, &mut state)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn gather_and_deliver_quest() -> Quest {
        Quest::new("q_herbs", "Gather Herbs")
            .with_description("Collect moonleaf and return to the herbalist.")
            .with_objective(Objective::new("collect", "Collect Moonleaf", 3))
            .with_objective(
                Objective::new("bonus", "Find Golden Leaf", 1)
                    .with_optional(true)
                    .with_hidden(true),
            )
            .with_objective(
                Objective::new("deliver", "Return to Herbalist", 1).with_prerequisite("collect"),
            )
            .with_reward(QuestReward {
                xp: 150,
                currency: 25,
                items: vec!["potion_small".into()],
                flags: vec!["herbalist_trust".into()],
            })
    }

    #[test]
    fn quest_lifecycle_with_chained_objectives_and_unlocks() {
        let mut log = QuestLog::new();
        let seen = Arc::new(Mutex::new(Vec::<QuestEvent>::new()));
        let seen_cb = Arc::clone(&seen);
        log.on_event(move |ev| {
            seen_cb.lock().unwrap().push(ev.clone());
        });

        log.add_quest(gather_and_deliver_quest()).unwrap();
        log.add_quest(
            Quest::new("q_brew", "Brew Elixir")
                .with_prerequisite("q_herbs")
                .with_objective(Objective::new("brew", "Brew 1 Elixir", 1)),
        )
        .unwrap();
        log.validate_graph().unwrap();

        assert_eq!(log.get("q_herbs").unwrap().state, QuestState::Available);
        assert_eq!(log.get("q_brew").unwrap().state, QuestState::Locked);

        // Cannot start locked quest.
        assert!(matches!(
            log.start_quest("q_brew"),
            Err(QuestError::InvalidTransition {
                from: QuestState::Locked,
                to: QuestState::Active,
                ..
            })
        ));

        log.start_quest("q_herbs").unwrap();
        let q = log.get("q_herbs").unwrap();
        assert_eq!(q.state, QuestState::Active);
        assert_eq!(
            q.objective("collect").unwrap().state,
            ObjectiveState::Active
        );
        assert_eq!(q.objective("bonus").unwrap().state, ObjectiveState::Active);
        assert_eq!(
            q.objective("deliver").unwrap().state,
            ObjectiveState::Locked
        );

        // Locked objective rejects progress.
        assert!(matches!(
            log.advance_objective("q_herbs", "deliver", 1),
            Err(QuestError::ObjectiveNotActive {
                state: ObjectiveState::Locked,
                ..
            })
        ));

        // Progress clamping + saturating add.
        log.advance_objective("q_herbs", "collect", 2).unwrap();
        assert_eq!(
            log.get("q_herbs")
                .unwrap()
                .objective("collect")
                .unwrap()
                .current,
            2
        );
        log.advance_objective("q_herbs", "collect", u32::MAX)
            .unwrap();

        let q = log.get("q_herbs").unwrap();
        assert_eq!(
            q.objective("collect").unwrap().state,
            ObjectiveState::Completed
        );
        assert_eq!(q.objective("collect").unwrap().current, 3);
        assert_eq!(
            q.objective("deliver").unwrap().state,
            ObjectiveState::Active
        );
        assert_eq!(q.required_progress(), (1, 2));

        // Completing the last required objective finishes the quest even though
        // the optional objective was never done, and unlocks q_brew.
        log.advance_objective("q_herbs", "deliver", 1).unwrap();
        let q_herbs = log.get("q_herbs").unwrap();
        assert_eq!(q_herbs.state, QuestState::Completed);
        assert_eq!(q_herbs.completion_count, 1);
        assert_eq!(q_herbs.progress_ratio(), 1.0);
        assert_eq!(log.get("q_brew").unwrap().state, QuestState::Available);

        // Callback received identical sequence to queued events.
        let drained = log.drain_events();
        let callback_events = seen.lock().unwrap().clone();
        assert_eq!(drained, callback_events);
        assert!(log.events().is_empty());
        assert!(drained.contains(&QuestEvent::QuestCompleted {
            quest_id: "q_herbs".into(),
            completion_count: 1,
        }));
        assert!(drained.contains(&QuestEvent::QuestUnlocked {
            quest_id: "q_brew".into(),
        }));
    }

    #[test]
    fn optional_vs_required_failure() {
        let mut log = QuestLog::new();
        log.add_quest(gather_and_deliver_quest()).unwrap();
        log.start_quest("q_herbs").unwrap();

        // Failing optional objective keeps quest active.
        log.fail_objective("q_herbs", "bonus").unwrap();
        assert_eq!(
            log.get("q_herbs")
                .unwrap()
                .objective("bonus")
                .unwrap()
                .state,
            ObjectiveState::Failed
        );
        assert_eq!(log.get("q_herbs").unwrap().state, QuestState::Active);

        // Failing required objective fails the parent quest.
        log.fail_objective("q_herbs", "collect").unwrap();
        assert_eq!(log.get("q_herbs").unwrap().state, QuestState::Failed);

        // Failed quests may be reset for retry.
        log.reset_quest("q_herbs").unwrap();
        let q = log.get("q_herbs").unwrap();
        assert_eq!(q.state, QuestState::Available);
        assert_eq!(
            q.objective("collect").unwrap().state,
            ObjectiveState::Locked
        );
        assert_eq!(q.objective("collect").unwrap().current, 0);
    }

    #[test]
    fn repeatable_and_non_repeatable_resets() {
        let mut log = QuestLog::new();
        log.add_quest(
            Quest::new("once", "One-Shot").with_objective(Objective::new("o", "Do it", 1)),
        )
        .unwrap();
        log.add_quest(
            Quest::new("daily", "Daily")
                .with_repeatable(true)
                .with_objective(Objective::new("o", "Do it", 1)),
        )
        .unwrap();

        log.start_quest("once").unwrap();
        log.advance_objective("once", "o", 1).unwrap();
        assert_eq!(
            log.reset_quest("once"),
            Err(QuestError::QuestNotRepeatable("once".into()))
        );

        log.start_quest("daily").unwrap();
        log.advance_objective("daily", "o", 1).unwrap();
        assert_eq!(log.get("daily").unwrap().completion_count, 1);

        log.reset_quest("daily").unwrap();
        log.start_quest("daily").unwrap();
        log.advance_objective("daily", "o", 1).unwrap();
        assert_eq!(log.get("daily").unwrap().completion_count, 2);
    }

    #[test]
    fn zero_target_objective_cascade_completes_quest() {
        let mut log = QuestLog::new();
        log.add_quest(
            Quest::new("instant", "Instant")
                .with_objective(Objective::new("a", "A", 0))
                .with_objective(Objective::new("b", "B", 0).with_prerequisite("a")),
        )
        .unwrap();

        let emitted = log.start_quest("instant").unwrap();
        assert_eq!(log.get("instant").unwrap().state, QuestState::Completed);
        assert!(emitted.contains(&QuestEvent::ObjectiveCompleted {
            quest_id: "instant".into(),
            objective_id: "a".into(),
        }));
        assert!(emitted.contains(&QuestEvent::ObjectiveCompleted {
            quest_id: "instant".into(),
            objective_id: "b".into(),
        }));
    }

    #[test]
    fn zero_objective_quest_requires_explicit_complete() {
        let mut log = QuestLog::new();
        log.add_quest(Quest::new("talk", "Speak to Elder")).unwrap();
        log.start_quest("talk").unwrap();
        assert_eq!(log.get("talk").unwrap().state, QuestState::Active);
        assert_eq!(log.get("talk").unwrap().progress_ratio(), 0.0);

        log.complete_quest("talk").unwrap();
        assert_eq!(log.get("talk").unwrap().state, QuestState::Completed);
        assert_eq!(log.get("talk").unwrap().progress_ratio(), 1.0);
    }

    #[test]
    fn set_objective_progress_supports_decrease_and_no_op() {
        let mut log = QuestLog::new();
        log.add_quest(
            Quest::new("hold", "Hold Charge").with_objective(Objective::new("charge", "Charge", 5)),
        )
        .unwrap();
        log.start_quest("hold").unwrap();

        let ev1 = log.set_objective_progress("hold", "charge", 3).unwrap();
        assert_eq!(ev1.len(), 1);
        let ev_noop = log.set_objective_progress("hold", "charge", 3).unwrap();
        assert!(ev_noop.is_empty());

        let ev2 = log.set_objective_progress("hold", "charge", 1).unwrap();
        assert_eq!(
            ev2,
            vec![QuestEvent::ObjectiveProgressed {
                quest_id: "hold".into(),
                objective_id: "charge".into(),
                current: 1,
                target: 5,
            }]
        );
    }

    #[test]
    fn validation_catches_duplicates_missing_and_cycles() {
        let mut log = QuestLog::new();
        assert!(matches!(
            log.add_quest(
                Quest::new("dup_obj", "Dup")
                    .with_objective(Objective::new("a", "A", 1))
                    .with_objective(Objective::new("a", "A2", 1)),
            ),
            Err(QuestError::DuplicateObjective { .. })
        ));
        assert!(matches!(
            log.add_quest(
                Quest::new("missing_obj", "Missing")
                    .with_objective(Objective::new("a", "A", 1).with_prerequisite("ghost")),
            ),
            Err(QuestError::MissingObjectivePrerequisite { .. })
        ));
        assert!(matches!(
            log.add_quest(
                Quest::new("cyc_obj", "Cycle")
                    .with_objective(Objective::new("a", "A", 1).with_prerequisite("b"))
                    .with_objective(Objective::new("b", "B", 1).with_prerequisite("a")),
            ),
            Err(QuestError::CyclicObjectiveDependency { .. })
        ));

        // Duplicate quest.
        log.add_quest(Quest::new("q1", "Q1")).unwrap();
        assert_eq!(
            log.add_quest(Quest::new("q1", "Q1 dup")),
            Err(QuestError::DuplicateQuest("q1".into()))
        );

        // Missing cross-quest prerequisite detected by validate_graph.
        let mut missing_log = QuestLog::new();
        missing_log
            .add_quest(Quest::new("q2", "Q2").with_prerequisite("nope"))
            .unwrap();
        assert!(matches!(
            missing_log.validate_graph(),
            Err(QuestError::MissingPrerequisite { .. })
        ));

        // Cross-quest cycle detected by validate_graph.
        let mut cycle_log = QuestLog::new();
        cycle_log
            .add_quest(Quest::new("a", "A").with_prerequisite("b"))
            .unwrap();
        cycle_log
            .add_quest(Quest::new("b", "B").with_prerequisite("a"))
            .unwrap();
        assert!(matches!(
            cycle_log.validate_graph(),
            Err(QuestError::CyclicDependency { .. })
        ));
    }

    #[test]
    fn one_shot_objective_progress_survives_retries_saves_and_reset() {
        let mut log = QuestLog::new();
        log.add_quest(
            Quest::new("daily", "Daily")
                .with_repeatable(true)
                .with_objective(Objective::new("a", "A", 2))
                .with_objective(Objective::new("b", "B", 1)),
        )
        .unwrap();

        // Old saves have no event IDs. A rejected delivery consumes no ID.
        let mut old_save = serde_json::to_value(&log).unwrap();
        old_save
            .as_object_mut()
            .unwrap()
            .remove("applied_objective_events");
        let mut log = QuestLog::from_json(&old_save.to_string()).unwrap();
        assert!(log.advance_objective_once("daily", "a", "e1", 1).is_err());
        log.start_quest("daily").unwrap();
        log.advance_objective_once("daily", "a", "e1", 1).unwrap();
        assert!(!log.drain_events().is_empty());

        let mut log = QuestLog::from_json(&log.to_json().unwrap()).unwrap();
        assert!(
            log.advance_objective_once("daily", "a", "e1", 1)
                .unwrap()
                .is_empty()
        );
        assert!(log.events().is_empty());
        assert_eq!(log.get("daily").unwrap().objective("a").unwrap().current, 1);

        log.advance_objective_once("daily", "b", "e1", 1).unwrap();
        log.advance_objective_once("daily", "a", "e2", 1).unwrap();
        assert!(
            log.advance_objective_once("daily", "a", "e2", 1)
                .unwrap()
                .is_empty()
        );
        assert_eq!(log.get("daily").unwrap().completion_count, 1);

        log.reset_quest("daily").unwrap();
        log.start_quest("daily").unwrap();
        assert!(
            log.advance_objective_once("daily", "a", "e1", 1)
                .unwrap()
                .is_empty()
        );
        assert_eq!(log.get("daily").unwrap().objective("a").unwrap().current, 0);
    }

    #[test]
    fn start_condition_rechecks_repeatable_prerequisites() {
        let mut log = QuestLog::new();
        log.add_quest(Quest::new("first", "First").with_repeatable(true))
            .unwrap();
        log.add_quest(Quest::new("next", "Next").with_prerequisite("first"))
            .unwrap();

        assert!(!log.can_start_quest("missing"));
        assert!(!log.can_start_quest("next"));
        log.start_quest("first").unwrap();
        assert!(!log.can_start_quest("first"));
        log.complete_quest("first").unwrap();
        assert!(log.can_start_quest("next"));
        log.reset_quest("first").unwrap();
        assert!(!log.can_start_quest("next"));
        assert!(log.start_quest("next").is_err());
    }

    #[test]
    fn serde_json_round_trip_preserves_state_and_events() {
        let mut log = QuestLog::new();
        log.add_quest(gather_and_deliver_quest()).unwrap();
        log.start_quest("q_herbs").unwrap();
        log.advance_objective("q_herbs", "collect", 2).unwrap();

        let json = log.to_json().unwrap();
        let restored = QuestLog::from_json(&json).unwrap();

        assert_eq!(restored.len(), 1);
        let q = restored.get("q_herbs").unwrap();
        assert_eq!(q.state, QuestState::Active);
        assert_eq!(q.objective("collect").unwrap().current, 2);
        assert_eq!(restored.events(), log.events());
    }

    #[test]
    fn out_of_order_quest_registration_unlocks_on_completion() {
        let mut log = QuestLog::new();
        // Register dependent before prerequisite.
        log.add_quest(Quest::new("step2", "Step 2").with_prerequisite("step1"))
            .unwrap();
        assert_eq!(log.get("step2").unwrap().state, QuestState::Locked);

        log.add_quest(Quest::new("step1", "Step 1").with_objective(Objective::new("go", "Go", 1)))
            .unwrap();
        log.validate_graph().unwrap();

        log.start_quest("step1").unwrap();
        log.advance_objective("step1", "go", 1).unwrap();
        assert_eq!(log.get("step2").unwrap().state, QuestState::Available);
        assert_eq!(log.quests_by_state(QuestState::Available).len(), 1);
        assert_eq!(log.quests_by_state(QuestState::Completed).len(), 1);
    }
}
