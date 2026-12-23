//! Deterministic AI `BehaviorTree` with composite, decorator, condition, and action nodes.

/// Result returned when ticking a behavior tree node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BtStatus {
    Success,
    Failure,
    Running,
}

impl BtStatus {
    #[inline]
    pub fn is_success(self) -> bool {
        matches!(self, Self::Success)
    }

    #[inline]
    pub fn is_failure(self) -> bool {
        matches!(self, Self::Failure)
    }

    #[inline]
    pub fn is_running(self) -> bool {
        matches!(self, Self::Running)
    }

    /// Inverts `Success` and `Failure`, leaving `Running` unchanged.
    #[inline]
    pub fn invert(self) -> Self {
        match self {
            Self::Success => Self::Failure,
            Self::Failure => Self::Success,
            Self::Running => Self::Running,
        }
    }
}

/// A node in a deterministic behavior tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtNode {
    /// Evaluates children left-to-right. Fails on the first `Failure`, yields on the first
    /// `Running`, and returns `Success` if all children succeed (including when empty).
    Sequence(Vec<BtNode>),
    /// Evaluates children left-to-right. Succeeds on the first `Success`, yields on the first
    /// `Running`, and returns `Failure` if all children fail (including when empty).
    Selector(Vec<BtNode>),
    /// Inverts the child's result (`Success` <-> `Failure`); propagates `Running` unchanged.
    Inverter(Box<BtNode>),
    /// Evaluates a named predicate. Returns `Success` if true, `Failure` if false.
    Condition(String),
    /// Executes a named action handler and returns its [`BtStatus`].
    Action(String),
}

impl BtNode {
    pub fn sequence(children: Vec<BtNode>) -> Self {
        Self::Sequence(children)
    }

    pub fn selector(children: Vec<BtNode>) -> Self {
        Self::Selector(children)
    }

    pub fn inverter(child: BtNode) -> Self {
        Self::Inverter(Box::new(child))
    }

    pub fn condition(name: impl Into<String>) -> Self {
        Self::Condition(name.into())
    }

    pub fn action(name: impl Into<String>) -> Self {
        Self::Action(name.into())
    }

    /// Total number of nodes in this subtree (including `self`).
    pub fn node_count(&self) -> usize {
        match self {
            Self::Sequence(children) | Self::Selector(children) => {
                1 + children.iter().map(Self::node_count).sum::<usize>()
            }
            Self::Inverter(child) => 1 + child.node_count(),
            Self::Condition(_) | Self::Action(_) => 1,
        }
    }

    /// Deterministically evaluates this node left-to-right against a shared context.
    pub fn evaluate<T, C, A>(&self, ctx: &mut T, condition: &mut C, action: &mut A) -> BtStatus
    where
        C: FnMut(&mut T, &str) -> bool,
        A: FnMut(&mut T, &str) -> BtStatus,
    {
        match self {
            Self::Sequence(children) => {
                for child in children {
                    let status = child.evaluate(ctx, condition, action);
                    if status != BtStatus::Success {
                        return status;
                    }
                }
                BtStatus::Success
            }
            Self::Selector(children) => {
                for child in children {
                    let status = child.evaluate(ctx, condition, action);
                    if status != BtStatus::Failure {
                        return status;
                    }
                }
                BtStatus::Failure
            }
            Self::Inverter(child) => child.evaluate(ctx, condition, action).invert(),
            Self::Condition(name) => {
                if condition(ctx, name.as_str()) {
                    BtStatus::Success
                } else {
                    BtStatus::Failure
                }
            }
            Self::Action(name) => action(ctx, name.as_str()),
        }
    }
}

/// Container around a root [`BtNode`] tracking tick count and last evaluation result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviorTree {
    pub root: BtNode,
    tick_count: u64,
    last_status: Option<BtStatus>,
}

impl BehaviorTree {
    pub fn new(root: BtNode) -> Self {
        Self {
            root,
            tick_count: 0,
            last_status: None,
        }
    }

    #[inline]
    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }

    #[inline]
    pub fn last_status(&self) -> Option<BtStatus> {
        self.last_status
    }

    #[inline]
    pub fn node_count(&self) -> usize {
        self.root.node_count()
    }

    /// Starts a resumable execution with an independent cursor for one NPC.
    /// The reactive [`Self::tick`] method and its statistics are independent of this session.
    pub fn execution(&self) -> BtExecution<'_> {
        BtExecution {
            root: &self.root,
            next: Step::Visit(&self.root),
            parents: Vec::new(),
        }
    }

    /// Resets tick statistics without modifying the tree structure.
    pub fn reset(&mut self) {
        self.tick_count = 0;
        self.last_status = None;
    }

    /// Executes one deterministic tick from the root node using the supplied context and callbacks.
    pub fn tick<T, C, A>(&mut self, ctx: &mut T, mut condition: C, mut action: A) -> BtStatus
    where
        C: FnMut(&mut T, &str) -> bool,
        A: FnMut(&mut T, &str) -> BtStatus,
    {
        let status = self.root.evaluate(ctx, &mut condition, &mut action);
        self.tick_count = self.tick_count.saturating_add(1);
        self.last_status = Some(status);
        status
    }
}

/// Per-NPC traversal memory for a shared, immutable tree. Completed siblings and
/// their conditions are skipped on resume. Action-specific state lives in the caller's context.
#[derive(Debug)]
pub struct BtExecution<'tree> {
    root: &'tree BtNode,
    next: Step<'tree>,
    parents: Vec<Parent<'tree>>,
}

#[derive(Debug, Clone, Copy)]
enum Step<'tree> {
    Visit(&'tree BtNode),
    ResumeAction(&'tree str),
    Return(BtStatus),
}

impl<'tree> Step<'tree> {
    fn after_action(name: &'tree str, status: BtStatus) -> Self {
        match status {
            BtStatus::Running => Self::ResumeAction(name),
            terminal => Self::Return(terminal),
        }
    }
}

#[derive(Debug)]
enum Parent<'tree> {
    Inverter,
    // Visit the remaining siblings only if the current child returns this status.
    Siblings(&'tree [BtNode], BtStatus),
}

impl<'tree> BtExecution<'tree> {
    /// Interrupts this traversal and starts the next tick at the root. If an action
    /// had returned `Running`, returns its name so the caller can cancel its work.
    pub fn interrupt(&mut self) -> Option<&'tree str> {
        let running = match self.next {
            Step::ResumeAction(name) => Some(name),
            _ => None,
        };
        self.parents.clear();
        self.next = Step::Visit(self.root);
        running
    }

    fn visit_children(&mut self, children: &'tree [BtNode], advance_on: BtStatus) -> Step<'tree> {
        match children.split_first() {
            Some((child, rest)) => {
                if !rest.is_empty() {
                    self.parents.push(Parent::Siblings(rest, advance_on));
                }
                Step::Visit(child)
            }
            None => Step::Return(advance_on),
        }
    }

    /// Advances by at most `budget` steps. Visiting a node, polling a running action,
    /// or processing one pending parent each costs one step. Zero leaves the cursor untouched.
    ///
    /// Returns `None` when the budget runs out. `Some(Running)` means the action
    /// yielded and will be polled on the next tick with a positive budget. A terminal
    /// result completes the traversal; the following tick starts at the root.
    pub fn tick<T, C, A>(
        &mut self,
        budget: usize,
        ctx: &mut T,
        mut condition: C,
        mut action: A,
    ) -> Option<BtStatus>
    where
        C: FnMut(&mut T, &str) -> bool,
        A: FnMut(&mut T, &str) -> BtStatus,
    {
        for _ in 0..budget {
            self.next = match self.next {
                Step::Visit(BtNode::Sequence(children)) => {
                    self.visit_children(children, BtStatus::Success)
                }
                Step::Visit(BtNode::Selector(children)) => {
                    self.visit_children(children, BtStatus::Failure)
                }
                Step::Visit(BtNode::Inverter(child)) => {
                    self.parents.push(Parent::Inverter);
                    Step::Visit(child)
                }
                Step::Visit(BtNode::Condition(name)) => Step::Return(if condition(ctx, name) {
                    BtStatus::Success
                } else {
                    BtStatus::Failure
                }),
                Step::Visit(BtNode::Action(name)) => Step::after_action(name, action(ctx, name)),
                Step::ResumeAction(name) => Step::after_action(name, action(ctx, name)),
                Step::Return(status) => match self.parents.pop() {
                    Some(Parent::Inverter) => Step::Return(status.invert()),
                    Some(Parent::Siblings(rest, advance_on)) if status == advance_on => {
                        self.visit_children(rest, advance_on)
                    }
                    _ => Step::Return(status),
                },
            };

            match self.next {
                Step::ResumeAction(_) => return Some(BtStatus::Running),
                Step::Return(status) if self.parents.is_empty() => {
                    self.next = Step::Visit(self.root);
                    return Some(status);
                }
                _ => {}
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgeted_execution_resumes_nested_work_without_replaying_actions() {
        let tree = BehaviorTree::new(BtNode::selector(vec![
            BtNode::sequence(vec![
                BtNode::action("prepare"),
                BtNode::inverter(BtNode::action("search")),
                BtNode::action("unreachable"),
            ]),
            BtNode::condition("fallback"),
        ]));
        let mut execution = tree.execution();
        let mut trace = Vec::new();
        let mut searched = false;
        let mut tick = |budget| {
            execution.tick(
                budget,
                &mut trace,
                |trace, name| {
                    trace.push(name.to_owned());
                    true
                },
                |trace, name| {
                    trace.push(name.to_owned());
                    if name == "search" && !searched {
                        searched = true;
                        BtStatus::Running
                    } else {
                        BtStatus::Success
                    }
                },
            )
        };

        // Selector, sequence, prepare, advance to inverter, enter inverter.
        for _ in 0..5 {
            assert_eq!(tick(1), None);
        }
        assert_eq!(tick(100), Some(BtStatus::Running));
        assert_eq!(tick(0), None);
        // Poll search, then unwind inverter, sequence and selector one step at a time.
        for _ in 0..4 {
            assert_eq!(tick(1), None);
        }
        assert_eq!(tick(1), Some(BtStatus::Success));
        assert_eq!(trace, ["prepare", "search", "search", "fallback"]);
    }

    #[test]
    fn interrupt_discards_only_this_npcs_progress_and_reports_the_running_action_once() {
        let tree = BehaviorTree::new(BtNode::sequence(vec![
            BtNode::condition("ready"),
            BtNode::action("walk"),
        ]));
        let mut first = tree.execution();
        let mut second = tree.execution();
        let mut checks = 0;
        let mut ready = |_: &mut (), _: &str| {
            checks += 1;
            true
        };
        let walking = |_: &mut (), _: &str| BtStatus::Running;

        assert_eq!(first.tick(3, &mut (), &mut ready, walking), None);
        assert_eq!(first.interrupt(), None); // walk is queued but has never run
        assert_eq!(
            first.tick(10, &mut (), &mut ready, walking),
            Some(BtStatus::Running)
        );
        assert_eq!(
            second.tick(10, &mut (), &mut ready, walking),
            Some(BtStatus::Running)
        );
        assert_eq!(first.tick(0, &mut (), &mut ready, walking), None);
        assert_eq!(first.interrupt(), Some("walk"));
        assert_eq!(first.interrupt(), None);
        assert_eq!(first.tick(1, &mut (), &mut ready, walking), None);
        assert_eq!(
            second.tick(1, &mut (), &mut ready, |_, _| BtStatus::Success),
            Some(BtStatus::Success)
        );
        assert_eq!(second.tick(1, &mut (), &mut ready, walking), None);
        assert_eq!(checks, 3);
    }

    #[test]
    fn sequence_short_circuits_on_failure_and_running() {
        let mut tree = BehaviorTree::new(BtNode::sequence(vec![
            BtNode::condition("has_target"),
            BtNode::action("move_to_target"),
            BtNode::action("attack"),
        ]));

        let mut log = Vec::new();
        let status = tree.tick(
            &mut log,
            |log, name| {
                log.push(format!("cond:{name}"));
                false
            },
            |log, name| {
                log.push(format!("act:{name}"));
                BtStatus::Success
            },
        );
        assert_eq!(status, BtStatus::Failure);
        assert_eq!(log, vec!["cond:has_target"]);

        log.clear();
        let status = tree.tick(
            &mut log,
            |log, name| {
                log.push(format!("cond:{name}"));
                true
            },
            |log, name| {
                log.push(format!("act:{name}"));
                if name == "move_to_target" {
                    BtStatus::Running
                } else {
                    BtStatus::Success
                }
            },
        );
        assert_eq!(status, BtStatus::Running);
        assert_eq!(log, vec!["cond:has_target", "act:move_to_target"]);

        log.clear();
        let status = tree.tick(
            &mut log,
            |log, name| {
                log.push(format!("cond:{name}"));
                true
            },
            |log, name| {
                log.push(format!("act:{name}"));
                BtStatus::Success
            },
        );
        assert_eq!(status, BtStatus::Success);
        assert_eq!(
            log,
            vec!["cond:has_target", "act:move_to_target", "act:attack"]
        );
        assert_eq!(tree.tick_count(), 3);
        assert_eq!(tree.last_status(), Some(BtStatus::Success));
    }

    #[test]
    fn selector_short_circuits_on_success_and_running() {
        let mut tree = BehaviorTree::new(BtNode::selector(vec![
            BtNode::action("flee"),
            BtNode::action("fight"),
            BtNode::action("idle"),
        ]));

        let mut log = Vec::new();
        let status = tree.tick(
            &mut log,
            |_, _| false,
            |log, name| {
                log.push(name.to_string());
                match name {
                    "flee" => BtStatus::Failure,
                    "fight" => BtStatus::Running,
                    _ => BtStatus::Success,
                }
            },
        );
        assert_eq!(status, BtStatus::Running);
        assert_eq!(log, vec!["flee", "fight"]);

        log.clear();
        let status = tree.tick(
            &mut log,
            |_, _| false,
            |log, name| {
                log.push(name.to_string());
                if name == "flee" {
                    BtStatus::Success
                } else {
                    BtStatus::Failure
                }
            },
        );
        assert_eq!(status, BtStatus::Success);
        assert_eq!(log, vec!["flee"]);

        log.clear();
        let status = tree.tick(
            &mut log,
            |_, _| false,
            |log, name| {
                log.push(name.to_string());
                BtStatus::Failure
            },
        );
        assert_eq!(status, BtStatus::Failure);
        assert_eq!(log, vec!["flee", "fight", "idle"]);
    }

    #[test]
    fn inverter_flips_success_and_failure_preserves_running() {
        let mut tree = BehaviorTree::new(BtNode::inverter(BtNode::action("a")));
        assert_eq!(
            tree.tick(&mut (), |_, _| false, |_, _| BtStatus::Success),
            BtStatus::Failure
        );
        assert_eq!(
            tree.tick(&mut (), |_, _| false, |_, _| BtStatus::Failure),
            BtStatus::Success
        );
        assert_eq!(
            tree.tick(&mut (), |_, _| false, |_, _| BtStatus::Running),
            BtStatus::Running
        );
    }

    #[test]
    fn empty_composites_follow_identity_semantics() {
        let mut empty_seq = BehaviorTree::new(BtNode::sequence(vec![]));
        assert_eq!(
            empty_seq.tick(&mut (), |_, _| false, |_, _| BtStatus::Failure),
            BtStatus::Success
        );

        let mut empty_sel = BehaviorTree::new(BtNode::selector(vec![]));
        assert_eq!(
            empty_sel.tick(&mut (), |_, _| true, |_, _| BtStatus::Success),
            BtStatus::Failure
        );
    }

    #[test]
    fn deterministic_composite_tree_and_reset() {
        let root = BtNode::selector(vec![
            BtNode::sequence(vec![
                BtNode::inverter(BtNode::condition("low_health")),
                BtNode::condition("enemy_visible"),
                BtNode::action("attack"),
            ]),
            BtNode::action("patrol"),
        ]);
        let mut tree = BehaviorTree::new(root);
        assert_eq!(tree.node_count(), 7);

        let run = |bt: &mut BehaviorTree, low_health: bool, enemy_visible: bool| {
            let mut trace = Vec::new();
            let status = bt.tick(
                &mut trace,
                |trace, name| {
                    let result = match name {
                        "low_health" => low_health,
                        "enemy_visible" => enemy_visible,
                        _ => false,
                    };
                    trace.push(format!("{name}={result}"));
                    result
                },
                |trace, name| {
                    trace.push(format!("act:{name}"));
                    BtStatus::Success
                },
            );
            (status, trace)
        };

        // Healthy and sees enemy -> attacks.
        let (s1, t1) = run(&mut tree, false, true);
        assert_eq!(s1, BtStatus::Success);
        assert_eq!(
            t1,
            vec!["low_health=false", "enemy_visible=true", "act:attack"]
        );

        // Repeated identical inputs produce identical output and trace.
        let (s2, t2) = run(&mut tree, false, true);
        assert_eq!(s2, s1);
        assert_eq!(t2, t1);

        // Low health -> inverter fails sequence -> falls back to patrol.
        let (s3, t3) = run(&mut tree, true, true);
        assert_eq!(s3, BtStatus::Success);
        assert_eq!(t3, vec!["low_health=true", "act:patrol"]);

        assert_eq!(tree.tick_count(), 3);
        tree.reset();
        assert_eq!(tree.tick_count(), 0);
        assert_eq!(tree.last_status(), None);
    }
}
