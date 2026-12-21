//! Cooperative fiber/task dependency DAG scheduler with topological wave batching
//! and cycle detection.

use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

/// Unique identifier for a scheduled fiber task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TaskId(pub u64);

impl TaskId {
    /// Creates a new [`TaskId`] from a raw integer value.
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// Returns the underlying integer identifier.
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Task({})", self.0)
    }
}

/// Cooperative execution state of a [`FiberTask`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TaskState {
    /// Waiting for one or more upstream dependencies to complete.
    #[default]
    Pending,
    /// All dependencies are satisfied and the task is ready to be dispatched.
    Ready,
    /// Currently executing on a worker or cooperative fiber.
    Running,
    /// Finished executing successfully.
    Completed,
    /// Cancelled prior to completion.
    Cancelled,
}

/// A unit of cooperative work with explicit upstream dependencies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FiberTask {
    /// Unique identifier for this task.
    pub id: TaskId,
    /// Human-readable label for debugging and profiling.
    pub name: String,
    /// Upstream tasks that must finish before this task may execute.
    pub dependencies: Vec<TaskId>,
    /// Dispatch priority within a wave (higher values are ordered first).
    pub priority: i32,
    /// Current cooperative lifecycle state.
    pub state: TaskState,
}

impl FiberTask {
    /// Creates a new pending task with no dependencies and default priority `0`.
    pub fn new(id: TaskId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            dependencies: Vec::new(),
            priority: 0,
            state: TaskState::Pending,
        }
    }

    /// Adds a single upstream dependency to this task.
    pub fn depends_on(mut self, dep: TaskId) -> Self {
        self.dependencies.push(dep);
        self
    }

    /// Adds multiple upstream dependencies to this task.
    pub fn with_dependencies(mut self, deps: impl IntoIterator<Item = TaskId>) -> Self {
        self.dependencies.extend(deps);
        self
    }

    /// Sets the task priority within its execution wave (higher runs first).
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }
}

/// A batch of tasks with no mutual dependencies that can execute in parallel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionWave {
    /// Zero-based sequential wave index.
    pub index: usize,
    /// Tasks scheduled in this wave, sorted by `(Reverse(priority), id)`.
    pub tasks: Vec<TaskId>,
}

/// Errors returned while mutating or scheduling the task dependency DAG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulerError {
    /// Attempted to insert a task whose [`TaskId`] already exists in the scheduler.
    DuplicateTask(TaskId),
    /// A task referenced an upstream dependency that is not registered.
    MissingDependency { task: TaskId, missing: TaskId },
    /// Dependency graph contains at least one cycle; contains the sorted unresolved tasks.
    CycleDetected(Vec<TaskId>),
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateTask(id) => write!(f, "duplicate task id: {id}"),
            Self::MissingDependency { task, missing } => {
                write!(f, "task {task} depends on missing task {missing}")
            }
            Self::CycleDetected(tasks) => {
                let ids: Vec<String> = tasks.iter().map(ToString::to_string).collect();
                write!(f, "dependency cycle detected involving: {}", ids.join(", "))
            }
        }
    }
}

impl Error for SchedulerError {}

/// Cooperative fiber/task dependency DAG scheduler.
///
/// Organizes [`FiberTask`] entries into parallelizable [`ExecutionWave`] batches
/// using Kahn's topological layering algorithm and rejects invalid or cyclic graphs.
#[derive(Debug, Clone, Default)]
pub struct FiberScheduler {
    tasks: BTreeMap<TaskId, FiberTask>,
    next_id: u64,
}

impl FiberScheduler {
    /// Creates an empty [`FiberScheduler`].
    pub fn new() -> Self {
        Self {
            tasks: BTreeMap::new(),
            next_id: 1,
        }
    }

    /// Registers a new task with an auto-allocated [`TaskId`] and returns that ID.
    pub fn add_task(
        &mut self,
        name: impl Into<String>,
        dependencies: impl IntoIterator<Item = TaskId>,
    ) -> TaskId {
        let id = self.allocate_id();
        let task = FiberTask::new(id, name).with_dependencies(dependencies);
        self.tasks.insert(id, task);
        id
    }

    /// Inserts an explicit [`FiberTask`], returning [`SchedulerError::DuplicateTask`]
    /// if its [`TaskId`] is already present.
    pub fn insert_task(&mut self, task: FiberTask) -> Result<TaskId, SchedulerError> {
        let id = task.id;
        if self.tasks.contains_key(&id) {
            return Err(SchedulerError::DuplicateTask(id));
        }
        if id.0 >= self.next_id {
            self.next_id = id.0.saturating_add(1);
        }
        self.tasks.insert(id, task);
        Ok(id)
    }

    /// Removes a task by ID and returns it if it existed.
    pub fn remove_task(&mut self, id: TaskId) -> Option<FiberTask> {
        self.tasks.remove(&id)
    }

    /// Returns an immutable reference to a task by ID.
    pub fn get_task(&self, id: TaskId) -> Option<&FiberTask> {
        self.tasks.get(&id)
    }

    /// Returns a mutable reference to a task by ID.
    pub fn get_task_mut(&mut self, id: TaskId) -> Option<&mut FiberTask> {
        self.tasks.get_mut(&id)
    }

    /// Returns the total number of registered tasks.
    pub fn task_count(&self) -> usize {
        self.tasks.len()
    }

    /// Returns `true` if no tasks are registered.
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Removes all registered tasks and resets ID allocation.
    pub fn clear(&mut self) {
        self.tasks.clear();
        self.next_id = 1;
    }

    /// Resets every registered task back to [`TaskState::Pending`].
    pub fn reset_states(&mut self) {
        for task in self.tasks.values_mut() {
            task.state = TaskState::Pending;
        }
    }

    /// Updates a task's cooperative lifecycle state, returning `false` if not found.
    pub fn mark_state(&mut self, id: TaskId, state: TaskState) -> bool {
        if let Some(task) = self.tasks.get_mut(&id) {
            task.state = state;
            true
        } else {
            false
        }
    }

    /// Returns all pending/ready tasks whose dependencies are all [`TaskState::Completed`],
    /// sorted deterministically by `(Reverse(priority), id)`.
    pub fn ready_tasks(&self) -> Vec<TaskId> {
        let mut ready: Vec<TaskId> = self
            .tasks
            .values()
            .filter(|task| matches!(task.state, TaskState::Pending | TaskState::Ready))
            .filter(|task| {
                task.dependencies.iter().all(|dep| {
                    self.tasks
                        .get(dep)
                        .is_some_and(|d| d.state == TaskState::Completed)
                })
            })
            .map(|task| task.id)
            .collect();
        self.sort_by_priority(&mut ready);
        ready
    }

    /// Computes parallelizable topological execution waves using Kahn's algorithm.
    ///
    /// Every task in a wave depends only on tasks from strictly earlier waves.
    /// Duplicate dependency edges on the same task are deduplicated before counting
    /// in-degrees. Returns [`SchedulerError::MissingDependency`] if any edge points
    /// to an unknown task, or [`SchedulerError::CycleDetected`] if the graph has a cycle.
    pub fn build_waves(&self) -> Result<Vec<ExecutionWave>, SchedulerError> {
        if self.tasks.is_empty() {
            return Ok(Vec::new());
        }

        let mut in_degree: BTreeMap<TaskId, usize> =
            self.tasks.keys().copied().map(|id| (id, 0)).collect();
        let mut dependents: BTreeMap<TaskId, Vec<TaskId>> = BTreeMap::new();

        for (&task_id, task) in &self.tasks {
            let mut unique_deps = BTreeSet::new();
            for &dep in &task.dependencies {
                if !self.tasks.contains_key(&dep) {
                    return Err(SchedulerError::MissingDependency {
                        task: task_id,
                        missing: dep,
                    });
                }
                if unique_deps.insert(dep) {
                    dependents.entry(dep).or_default().push(task_id);
                    *in_degree.entry(task_id).or_default() += 1;
                }
            }
        }

        let mut frontier: Vec<TaskId> = in_degree
            .iter()
            .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
            .collect();
        self.sort_by_priority(&mut frontier);

        let mut waves = Vec::new();
        let mut scheduled = 0usize;

        while !frontier.is_empty() {
            let mut next_frontier = Vec::new();
            for &id in &frontier {
                scheduled += 1;
                if let Some(children) = dependents.get(&id) {
                    for &child in children {
                        if let Some(deg) = in_degree.get_mut(&child) {
                            *deg -= 1;
                            if *deg == 0 {
                                next_frontier.push(child);
                            }
                        }
                    }
                }
            }

            let index = waves.len();
            waves.push(ExecutionWave {
                index,
                tasks: frontier,
            });

            self.sort_by_priority(&mut next_frontier);
            frontier = next_frontier;
        }

        if scheduled < self.tasks.len() {
            let remaining: Vec<TaskId> = in_degree
                .into_iter()
                .filter_map(|(id, deg)| (deg > 0).then_some(id))
                .collect();
            return Err(SchedulerError::CycleDetected(remaining));
        }

        Ok(waves)
    }

    /// Returns a flattened topological execution order across all waves.
    pub fn topological_order(&self) -> Result<Vec<TaskId>, SchedulerError> {
        Ok(self
            .build_waves()?
            .into_iter()
            .flat_map(|wave| wave.tasks)
            .collect())
    }

    /// Cooperatively executes all tasks wave-by-wave on the calling thread,
    /// updating each task's state (`Ready -> Running -> Completed`).
    pub fn execute_waves<F>(
        &mut self,
        mut run_task: F,
    ) -> Result<Vec<ExecutionWave>, SchedulerError>
    where
        F: FnMut(&FiberTask),
    {
        let waves = self.build_waves()?;
        for wave in &waves {
            for &id in &wave.tasks {
                if let Some(task) = self.tasks.get_mut(&id) {
                    task.state = TaskState::Ready;
                }
            }
            for &id in &wave.tasks {
                if let Some(task) = self.tasks.get_mut(&id) {
                    task.state = TaskState::Running;
                }
                if let Some(task) = self.tasks.get(&id) {
                    run_task(task);
                }
                if let Some(task) = self.tasks.get_mut(&id) {
                    task.state = TaskState::Completed;
                }
            }
        }
        Ok(waves)
    }

    fn allocate_id(&mut self) -> TaskId {
        while self.tasks.contains_key(&TaskId(self.next_id)) {
            self.next_id = self.next_id.saturating_add(1);
        }
        let id = TaskId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn sort_by_priority(&self, ids: &mut [TaskId]) {
        ids.sort_by_key(|id| {
            let priority = self.tasks.get(id).map_or(0, |t| t.priority);
            (Reverse(priority), *id)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_scheduler_produces_no_waves() {
        let scheduler = FiberScheduler::new();
        assert!(scheduler.is_empty());
        assert_eq!(scheduler.build_waves().unwrap(), Vec::new());
        assert_eq!(scheduler.topological_order().unwrap(), Vec::new());
    }

    #[test]
    fn independent_tasks_batch_into_single_wave_by_priority() {
        let mut scheduler = FiberScheduler::new();
        let low = scheduler
            .insert_task(FiberTask::new(TaskId(1), "low").with_priority(1))
            .unwrap();
        let high = scheduler
            .insert_task(FiberTask::new(TaskId(2), "high").with_priority(10))
            .unwrap();
        let mid_a = scheduler
            .insert_task(FiberTask::new(TaskId(3), "mid_a").with_priority(5))
            .unwrap();
        let mid_b = scheduler
            .insert_task(FiberTask::new(TaskId(4), "mid_b").with_priority(5))
            .unwrap();

        let waves = scheduler.build_waves().unwrap();
        assert_eq!(waves.len(), 1);
        assert_eq!(waves[0].index, 0);
        assert_eq!(waves[0].tasks, vec![high, mid_a, mid_b, low]);
    }

    #[test]
    fn linear_chain_produces_sequential_waves() {
        let mut scheduler = FiberScheduler::new();
        let a = scheduler.add_task("physics_step", []);
        let b = scheduler.add_task("animation_eval", [a]);
        let c = scheduler.add_task("render_extract", [b]);

        let waves = scheduler.build_waves().unwrap();
        assert_eq!(
            waves,
            vec![
                ExecutionWave {
                    index: 0,
                    tasks: vec![a]
                },
                ExecutionWave {
                    index: 1,
                    tasks: vec![b]
                },
                ExecutionWave {
                    index: 2,
                    tasks: vec![c]
                },
            ]
        );
        assert_eq!(scheduler.topological_order().unwrap(), vec![a, b, c]);
    }

    #[test]
    fn diamond_dag_batches_middle_wave_in_parallel() {
        let mut scheduler = FiberScheduler::new();
        let input = scheduler.add_task("input", []);
        let ai = scheduler.add_task("ai", [input]);
        let physics = scheduler.add_task("physics", [input]);
        let render = scheduler.add_task("render", [ai, physics]);

        let waves = scheduler.build_waves().unwrap();
        assert_eq!(waves.len(), 3);
        assert_eq!(waves[0].tasks, vec![input]);
        assert_eq!(waves[1].tasks, vec![ai, physics]);
        assert_eq!(waves[2].tasks, vec![render]);
    }

    #[test]
    fn duplicate_dependency_edges_are_deduplicated() {
        let mut scheduler = FiberScheduler::new();
        let a = scheduler.add_task("a", []);
        let b = scheduler.add_task("b", [a, a, a]);

        let waves = scheduler.build_waves().unwrap();
        assert_eq!(waves.len(), 2);
        assert_eq!(waves[0].tasks, vec![a]);
        assert_eq!(waves[1].tasks, vec![b]);
    }

    #[test]
    fn detects_self_cycle() {
        let mut scheduler = FiberScheduler::new();
        let id = TaskId(7);
        scheduler
            .insert_task(FiberTask::new(id, "self_loop").depends_on(id))
            .unwrap();

        assert_eq!(
            scheduler.build_waves(),
            Err(SchedulerError::CycleDetected(vec![id]))
        );
    }

    #[test]
    fn detects_multi_node_cycle_with_acyclic_prefix() {
        let mut scheduler = FiberScheduler::new();
        let root = scheduler.add_task("root", []);
        let a = TaskId(10);
        let b = TaskId(11);
        let c = TaskId(12);
        let tail = TaskId(13);

        scheduler
            .insert_task(FiberTask::new(a, "a").with_dependencies([root, c]))
            .unwrap();
        scheduler
            .insert_task(FiberTask::new(b, "b").depends_on(a))
            .unwrap();
        scheduler
            .insert_task(FiberTask::new(c, "c").depends_on(b))
            .unwrap();
        scheduler
            .insert_task(FiberTask::new(tail, "tail").depends_on(c))
            .unwrap();

        assert_eq!(
            scheduler.build_waves(),
            Err(SchedulerError::CycleDetected(vec![a, b, c, tail]))
        );
    }

    #[test]
    fn rejects_missing_dependency_and_duplicate_task_id() {
        let mut scheduler = FiberScheduler::new();
        let a = TaskId(1);
        scheduler.insert_task(FiberTask::new(a, "a")).unwrap();
        assert_eq!(
            scheduler.insert_task(FiberTask::new(a, "dup")),
            Err(SchedulerError::DuplicateTask(a))
        );

        let b = TaskId(2);
        let missing = TaskId(99);
        scheduler
            .insert_task(FiberTask::new(b, "b").depends_on(missing))
            .unwrap();
        assert_eq!(
            scheduler.build_waves(),
            Err(SchedulerError::MissingDependency { task: b, missing })
        );
    }

    #[test]
    fn cooperative_state_tracking_and_execute_waves() {
        let mut scheduler = FiberScheduler::new();
        let a = scheduler.add_task("a", []);
        let b = scheduler.add_task("b", [a]);
        let c = scheduler.add_task("c", [a]);
        let d = scheduler.add_task("d", [b, c]);

        assert_eq!(scheduler.ready_tasks(), vec![a]);
        let mut executed = Vec::new();
        let waves = scheduler
            .execute_waves(|task| executed.push(task.id))
            .unwrap();

        assert_eq!(waves.len(), 3);
        assert_eq!(executed, vec![a, b, c, d]);
        for id in [a, b, c, d] {
            assert_eq!(scheduler.get_task(id).unwrap().state, TaskState::Completed);
        }
        assert!(scheduler.ready_tasks().is_empty());

        scheduler.reset_states();
        assert_eq!(scheduler.ready_tasks(), vec![a]);
        assert!(scheduler.mark_state(a, TaskState::Completed));
        assert_eq!(scheduler.ready_tasks(), vec![b, c]);
    }
}
