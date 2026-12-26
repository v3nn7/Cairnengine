//! Edits of a block program by path. No drawing and no pointer state.
use cairn_components::comp_blocks::{Arg, Block, MAX_DEPTH, Op, Shape, Stack};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Body(usize),
    Other(usize),
    Arg(usize),
}
/// A block, or the gap before it. The first step is always `Body` and indexes the stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    pub stack: usize,
    pub steps: Vec<Step>,
}
impl Path {
    pub fn root(stack: usize, index: usize) -> Self {
        Self {
            stack,
            steps: vec![Step::Body(index)],
        }
    }
    pub fn then(&self, step: Step) -> Self {
        let mut next = self.clone();
        next.steps.push(step);
        next
    }
}

pub fn block_mut<'a>(stacks: &'a mut [Stack], path: &Path) -> Option<&'a mut Block> {
    let (Step::Body(first), rest) = path.steps.split_first()? else {
        return None;
    };
    let mut block = stacks.get_mut(path.stack)?.blocks.get_mut(*first)?;
    for step in rest {
        block = match *step {
            Step::Body(i) => block.body.get_mut(i)?,
            Step::Other(i) => block.other.get_mut(i)?,
            Step::Arg(i) => match block.args.get_mut(i)? {
                Arg::Block(inner) => inner,
                _ => return None,
            },
        };
    }
    Some(block)
}
/// The list holding `path` and the index in it. `None` for value slots.
fn list_mut<'a>(stacks: &'a mut [Stack], path: &Path) -> Option<(&'a mut Vec<Block>, usize)> {
    let (last, parents) = path.steps.split_last()?;
    if parents.is_empty() {
        let Step::Body(i) = *last else { return None };
        return Some((&mut stacks.get_mut(path.stack)?.blocks, i));
    }
    let parent = Path {
        stack: path.stack,
        steps: parents.to_vec(),
    };
    let block = block_mut(stacks, &parent)?;
    match *last {
        Step::Body(i) => Some((&mut block.body, i)),
        Step::Other(i) => Some((&mut block.other, i)),
        Step::Arg(_) => None,
    }
}

/// Removes a block and everything below it, or with `single` only the block.
pub fn take(stacks: &mut Vec<Stack>, path: &Path, single: bool) -> Vec<Block> {
    let taken = if let Some(Step::Arg(i)) = path.steps.last() {
        let mut parent = path.clone();
        parent.steps.pop();
        block_mut(stacks, &parent).and_then(|b| {
            let empty = b.op.spec().slots.get(*i)?.default_arg();
            match std::mem::replace(b.args.get_mut(*i)?, empty) {
                Arg::Block(inner) => Some(vec![*inner]),
                _ => None,
            }
        })
    } else {
        list_mut(stacks, path)
            .filter(|(list, i)| *i < list.len())
            .map(|(list, i)| {
                let end = if single { i + 1 } else { list.len() };
                list.drain(i..end).collect()
            })
    };
    stacks.retain(|s| !s.blocks.is_empty());
    taken.unwrap_or_default()
}

/// Whether `held` fits into the gap at `path`: hats stay on top, nothing follows an end.
pub fn fits(stacks: &mut [Stack], path: &Path, held: &[Block]) -> bool {
    let shape = |b: &Block| b.op.spec().shape;
    let (Some(first), Some(last)) = (held.first(), held.last()) else {
        return false;
    };
    let depth = path.steps.len() + held.iter().map(Block::depth).max().unwrap_or(0);
    if shape(first) == Shape::Hat || shape(first).is_value() || depth > MAX_DEPTH + 1 {
        return false;
    }
    let Some((list, i)) = list_mut(stacks, path) else {
        return false;
    };
    let after = list.get(i);
    let before = i.checked_sub(1).and_then(|i| list.get(i));
    i <= list.len()
        && !after.is_some_and(|b| shape(b) == Shape::Hat || shape(b).is_value())
        && !before.is_some_and(|b| shape(b).is_end() || shape(b).is_value())
        && (after.is_none() || !shape(last).is_end())
}
pub fn insert(stacks: &mut [Stack], path: &Path, held: Vec<Block>) {
    if let Some((list, i)) = list_mut(stacks, path) {
        let i = i.min(list.len());
        list.splice(i..i, held);
    }
}

/// Whether a value block fits into slot `i` of the block at `path`.
pub fn fits_slot(stacks: &mut [Stack], path: &Path, i: usize, held: &Block) -> bool {
    path.steps.len() + 1 + held.depth() <= MAX_DEPTH + 1
        && block_mut(stacks, path)
            .and_then(|b| b.op.spec().slots.get(i))
            .is_some_and(|slot| slot.accepts(held.op.spec().shape))
}
/// Puts a value into a slot and returns the block it pushed out.
pub fn plug(stacks: &mut [Stack], path: &Path, i: usize, value: Arg) -> Option<Block> {
    let slot = block_mut(stacks, path)?.args.get_mut(i)?;
    match std::mem::replace(slot, value) {
        Arg::Block(old) => Some(*old),
        _ => None,
    }
}

/// Adds a clicked palette block: into the selected empty loop, else after the selected block,
/// else at the end of its stack, else as a new stack at `free`. Returns where it went.
pub fn append(stacks: &mut Vec<Stack>, after: Option<Path>, block: Block, free: [f32; 2]) -> Path {
    let mut gaps = Vec::new();
    if let Some(mut path) = after {
        // A selected value stands for the command that holds it.
        while let Some(Step::Arg(_)) = path.steps.last() {
            path.steps.pop();
        }
        if block_mut(stacks, &path)
            .is_some_and(|b| b.op.spec().shape.has_body() && b.body.is_empty())
        {
            gaps.push(path.then(Step::Body(0)));
        }
        let mut next = path.clone();
        if let Some(Step::Body(i) | Step::Other(i)) = next.steps.last_mut() {
            *i += 1;
        }
        gaps.push(next);
        gaps.extend(
            stacks
                .get(path.stack)
                .map(|s| Path::root(path.stack, s.blocks.len())),
        );
    } else if let Some(last) = stacks.last() {
        gaps.push(Path::root(stacks.len() - 1, last.blocks.len()));
    }
    let held = vec![block];
    if let Some(gap) = gaps.into_iter().find(|gap| fits(stacks, gap, &held)) {
        insert(stacks, &gap, held);
        return gap;
    }
    stacks.push(Stack {
        at: free,
        blocks: held,
    });
    Path::root(stacks.len() - 1, 0)
}
/// Copies a block and everything below it next to the original.
pub fn duplicate(stacks: &mut Vec<Stack>, path: &Path) -> Option<Path> {
    let [x, y] = stacks.get(path.stack)?.at;
    let blocks = take(&mut stacks.clone(), path, false);
    if blocks.is_empty() {
        return None;
    }
    stacks.push(Stack {
        at: [x + 40.0, y + 40.0],
        blocks,
    });
    Some(Path::root(stacks.len() - 1, 0))
}

/// Names used by variable blocks, for the dropdown.
pub fn variables(stacks: &[Stack]) -> Vec<String> {
    fn visit(b: &Block, out: &mut Vec<String>) {
        if matches!(b.op, Op::Variable | Op::SetVariable | Op::ChangeVariable)
            && let Some(Arg::Text(name)) = b.args.first()
            && !out.contains(name)
        {
            out.push(name.clone());
        }
        for arg in &b.args {
            if let Arg::Block(inner) = arg {
                visit(inner, out);
            }
        }
        for inner in b.body.iter().chain(&b.other) {
            visit(inner, out);
        }
    }
    let mut out = Vec::new();
    for block in stacks.iter().flat_map(|s| &s.blocks) {
        visit(block, &mut out);
    }
    out.sort();
    out
}

/// Ready scripts offered for an empty object.
pub fn example(name: &str) -> Vec<Block> {
    let b = Block::new;
    match name {
        "Spin" => vec![
            b(Op::WhenStart),
            b(Op::Forever).body(vec![b(Op::Turn).with(["y".into(), 2.0.into()])]),
        ],
        "Coin" => vec![
            b(Op::WhenTouch),
            b(Op::ChangeVariable),
            b(Op::Say).with([b(Op::Join)
                .with(["score: ".into(), b(Op::Variable).into()])
                .into()]),
            b(Op::Delete),
        ],
        // Hover up and down.
        _ => {
            let shift = |by: f64| {
                let change = b(Op::ChangeAxis).with(["y".into(), by.into()]);
                b(Op::Repeat).with([60.0.into()]).body(vec![change])
            };
            vec![
                b(Op::WhenStart),
                b(Op::Forever).body(vec![shift(0.02), shift(-0.02)]),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(ops: &[Op]) -> Stack {
        Stack {
            at: [0.0; 2],
            blocks: ops.iter().map(|&op| Block::new(op)).collect(),
        }
    }
    fn ops(blocks: &[Block]) -> Vec<Op> {
        blocks.iter().map(|b| b.op).collect()
    }

    #[test]
    fn lifting_takes_the_tail_and_empty_stacks_vanish() {
        let mut s = vec![stack(&[Op::WhenStart, Op::Show, Op::Hide])];
        let held = take(&mut s, &Path::root(0, 1), false);
        assert_eq!(ops(&held), [Op::Show, Op::Hide]);
        insert(&mut s, &Path::root(0, 1), held);
        assert_eq!(ops(&take(&mut s, &Path::root(0, 1), true)), [Op::Show]);
        assert_eq!(ops(&s[0].blocks), [Op::WhenStart, Op::Hide]);
        take(&mut s, &Path::root(0, 0), false);
        assert!(s.is_empty());
        assert!(take(&mut s, &Path::root(3, 0), false).is_empty());
    }

    #[test]
    fn gaps_respect_hats_and_ends() {
        let mut s = vec![stack(&[Op::WhenStart, Op::Forever])];
        let show = [Block::new(Op::Show)];
        let gap = |i| Path::root(0, i);
        assert!(!fits(&mut s, &gap(0), &show));
        assert!(fits(&mut s, &gap(1), &show));
        assert!(!fits(&mut s, &gap(2), &show));
        assert!(!fits(&mut s, &gap(1), &[Block::new(Op::Delete)]));
        assert!(!fits(&mut s, &gap(1), &[Block::new(Op::WhenKey)]));
        assert!(!fits(&mut s, &gap(1), &[Block::new(Op::Timer)]));
        let inside = gap(1).then(Step::Body(0));
        assert!(fits(&mut s, &inside, &[Block::new(Op::Delete)]));
        insert(&mut s, &inside, show.to_vec());
        assert_eq!(s[0].blocks[1].body[0].op, Op::Show);
    }

    #[test]
    fn values_plug_in_push_out_and_lift_back() {
        let mut s = vec![stack(&[Op::If, Op::Say])];
        let (cond, say) = (Path::root(0, 0), Path::root(0, 1));
        assert!(!fits_slot(&mut s, &cond, 0, &Block::new(Op::Timer)));
        assert!(fits_slot(&mut s, &cond, 0, &Block::new(Op::Greater)));
        assert!(fits_slot(&mut s, &say, 0, &Block::new(Op::Timer)));
        assert!(plug(&mut s, &say, 0, Block::new(Op::Timer).into()).is_none());
        let old = plug(&mut s, &say, 0, Block::new(Op::Variable).into());
        assert_eq!(old.unwrap().op, Op::Timer);
        assert_eq!(variables(&s), ["score"]);
        let held = take(&mut s, &say.then(Step::Arg(0)), false);
        assert_eq!(held[0].op, Op::Variable);
        assert_eq!(s[0].blocks[1], Block::new(Op::Say));
    }

    #[test]
    fn nesting_stops_at_the_file_limit() {
        let mut s = vec![stack(&[Op::WhenStart, Op::If])];
        let mut path = Path::root(0, 1).then(Step::Body(0));
        while fits(&mut s, &path, &[Block::new(Op::If)]) {
            insert(&mut s, &path, vec![Block::new(Op::If)]);
            path = path.then(Step::Body(0));
        }
        assert_eq!(s[0].blocks[1].depth(), MAX_DEPTH);
    }

    #[test]
    fn clicked_blocks_chain_into_a_script() {
        let mut s = Vec::new();
        let mut at = None;
        for op in [Op::WhenStart, Op::Forever, Op::Turn, Op::Move] {
            at = Some(append(&mut s, at, Block::new(op), [5.0, 6.0]));
        }
        assert_eq!((s.len(), s[0].at), (1, [5.0, 6.0]));
        assert_eq!(ops(&s[0].blocks), [Op::WhenStart, Op::Forever]);
        assert_eq!(ops(&s[0].blocks[1].body), [Op::Turn, Op::Move]);
        // Nothing fits after `forever`, and values never join a stack.
        let end = append(
            &mut s,
            Some(Path::root(0, 1).then(Step::Body(9))),
            Block::new(Op::Show),
            [0.0; 2],
        );
        assert_eq!(end, Path::root(1, 0));
        let value = append(&mut s, None, Block::new(Op::Timer), [0.0; 2]);
        assert_eq!(value, Path::root(2, 0));
        assert_eq!(duplicate(&mut s, &Path::root(0, 1)), Some(Path::root(3, 0)));
        assert_eq!(s[3].blocks, s[0].blocks[1..]);
    }

    #[test]
    fn examples_are_runnable() {
        for name in ["Spin", "Coin", "Hover"] {
            let blocks = example(name);
            assert_eq!(blocks[0].op.spec().shape, Shape::Hat);
            assert!(blocks.len() > 1);
        }
    }
}
