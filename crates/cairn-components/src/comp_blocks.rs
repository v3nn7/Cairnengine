//! Scratch-like block scripts stored on an entity. Data and block descriptions only;
//! `cairn_dynamics::block_play` runs them and the editor draws them from the same table.
use serde::{Deserialize, Serialize};

/// Deepest allowed nesting. Keeps saved scenes below serde_json's recursion limit.
pub const MAX_DEPTH: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlocksComponent {
    pub enabled: bool,
    pub stacks: Vec<Stack>,
}
impl Default for BlocksComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            stacks: Vec::new(),
        }
    }
}

/// Blocks snapped together, at a position on the editor canvas. Only stacks that start
/// with a hat block ever run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stack {
    pub at: [f32; 2],
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub op: Op,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<Arg>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<Block>,
    /// The `else` part of [`Op::IfElse`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other: Vec<Block>,
}
impl Block {
    pub fn new(op: Op) -> Self {
        Self {
            op,
            args: op.spec().slots.iter().map(|s| s.default_arg()).collect(),
            body: Vec::new(),
            other: Vec::new(),
        }
    }
    pub fn with(mut self, args: impl IntoIterator<Item = Arg>) -> Self {
        for (slot, arg) in self.args.iter_mut().zip(args) {
            *slot = arg;
        }
        self
    }
    pub fn body(mut self, blocks: Vec<Block>) -> Self {
        self.body = blocks;
        self
    }
    /// Adds missing slots of a hand-written or older file and drops surplus ones.
    pub fn repair(&mut self) {
        let slots = self.op.spec().slots;
        self.args.truncate(slots.len());
        for slot in &slots[self.args.len()..] {
            self.args.push(slot.default_arg());
        }
        for arg in &mut self.args {
            if let Arg::Block(b) = arg {
                b.repair();
            }
        }
        for b in self.body.iter_mut().chain(&mut self.other) {
            b.repair();
        }
    }
    pub fn depth(&self) -> usize {
        let args = self.args.iter().map(|a| match a {
            Arg::Block(b) => b.depth(),
            _ => 0,
        });
        let inner = self.body.iter().chain(&self.other).map(Self::depth);
        1 + args.chain(inner).max().unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Arg {
    /// An unfilled condition; counts as false.
    Empty,
    Num(f64),
    Text(String),
    Block(Box<Block>),
}
impl From<f64> for Arg {
    /// JSON cannot store NaN or infinity.
    fn from(v: f64) -> Self {
        Self::Num(if v.is_finite() { v } else { 0.0 })
    }
}
impl From<&str> for Arg {
    fn from(v: &str) -> Self {
        Self::Text(v.into())
    }
}
impl From<Block> for Arg {
    fn from(v: Block) -> Self {
        Self::Block(Box::new(v))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Events,
    Motion,
    Looks,
    Control,
    Sensing,
    Operators,
    Variables,
}
impl Category {
    pub const ALL: [Self; 7] = [
        Self::Events,
        Self::Motion,
        Self::Looks,
        Self::Control,
        Self::Sensing,
        Self::Operators,
        Self::Variables,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Events => "Events",
            Self::Motion => "Motion",
            Self::Looks => "Looks",
            Self::Control => "Control",
            Self::Sensing => "Sensing",
            Self::Operators => "Operators",
            Self::Variables => "Variables",
        }
    }
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Events => [224, 172, 0],
            Self::Motion => [76, 151, 255],
            Self::Looks => [153, 102, 255],
            Self::Control => [240, 148, 26],
            Self::Sensing => [64, 160, 196],
            Self::Operators => [72, 174, 78],
            Self::Variables => [240, 122, 20],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Starts a stack.
    Hat,
    Command,
    /// Wraps one list of blocks.
    Wrap,
    /// Wraps two lists.
    WrapElse,
    /// Nothing can follow it.
    End,
    /// [`Self::Wrap`] that nothing can follow.
    WrapEnd,
    /// Rounded value.
    Value,
    /// Pointed yes/no value.
    Condition,
}
impl Shape {
    pub fn is_value(self) -> bool {
        matches!(self, Self::Value | Self::Condition)
    }
    pub fn has_body(self) -> bool {
        matches!(self, Self::Wrap | Self::WrapElse | Self::WrapEnd)
    }
    pub fn is_end(self) -> bool {
        matches!(self, Self::End | Self::WrapEnd)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slot {
    Num(f64),
    Text(&'static str),
    /// Takes only [`Shape::Condition`] blocks.
    Bool,
    /// Fixed list; accepts no blocks.
    Choice(&'static [&'static str]),
    /// Keyboard key from [`KEYS`].
    Key(&'static str),
    /// Object name or tag, or one of [`TARGETS`].
    Target(&'static str),
    Variable,
}
impl Slot {
    pub fn default_arg(self) -> Arg {
        match self {
            Self::Num(v) => Arg::Num(v),
            Self::Text(t) | Self::Key(t) | Self::Target(t) => Arg::Text(t.into()),
            Self::Bool => Arg::Empty,
            Self::Choice(all) => Arg::Text(all[0].into()),
            Self::Variable => Arg::Text("score".into()),
        }
    }
    /// Whether a value block of this shape can be dropped here.
    pub fn accepts(self, shape: Shape) -> bool {
        match self {
            Self::Num(_) | Self::Text(_) | Self::Target(_) => shape.is_value(),
            Self::Bool => shape == Shape::Condition,
            Self::Choice(_) | Self::Key(_) | Self::Variable => false,
        }
    }
}

pub struct Spec {
    pub category: Category,
    pub shape: Shape,
    /// `%` marks each slot in order.
    pub label: &'static str,
    pub slots: &'static [Slot],
}

pub const AXES: &[&str] = &["x", "y", "z"];
/// Special targets next to object names and tags.
pub const TARGETS: &[&str] = &["player", "myself"];
pub const KEYS: &[&str] = &[
    "any",
    "Space",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Enter",
    "ShiftLeft",
    "ControlLeft",
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
];

macro_rules! ops {
    ($($op:ident $category:ident $shape:ident $label:literal [$($slot:expr),*];)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Op { $($op),* }
        impl Op {
            /// Palette order.
            pub const ALL: &'static [Self] = &[$(Self::$op),*];
            pub fn spec(self) -> &'static Spec {
                #[allow(unused_imports)]
                use Slot::*;
                match self {
                    $(Self::$op => &Spec {
                        category: Category::$category,
                        shape: Shape::$shape,
                        label: $label,
                        slots: &[$($slot),*],
                    }),*
                }
            }
        }
    };
}
ops! {
    WhenStart Events Hat "when play starts" [];
    WhenKey Events Hat "when % key pressed" [Key("Space")];
    WhenTouch Events Hat "when I touch %" [Target("player")];
    WhenMessage Events Hat "when I receive %" [Text("message1")];
    Broadcast Events Command "broadcast %" [Text("message1")];
    BroadcastWait Events Command "broadcast % and wait" [Text("message1")];

    Move Motion Command "move % m forward" [Num(0.1)];
    ChangeAxis Motion Command "change % by %" [Choice(AXES), Num(0.1)];
    SetAxis Motion Command "set % to %" [Choice(AXES), Num(0.0)];
    GoTo Motion Command "go to x % y % z %" [Num(0.0), Num(1.0), Num(0.0)];
    GoToTarget Motion Command "go to %" [Target("player")];
    Glide Motion Command "glide % s to x % y % z %" [Num(1.0), Num(0.0), Num(1.0), Num(0.0)];
    Turn Motion Command "turn % by % degrees" [Choice(&["y", "x", "z"]), Num(5.0)];
    PointAt Motion Command "point towards %" [Target("player")];
    Push Motion Command "launch at x % y % z % m/s" [Num(0.0), Num(5.0), Num(0.0)];
    Position Motion Value "my %" [Choice(AXES)];
    Angle Motion Value "my % rotation" [Choice(&["y", "x", "z"])];

    Say Looks Command "say %" [Text("Hello!")];
    Show Looks Command "show" [];
    Hide Looks Command "hide" [];
    SetSize Looks Command "set size to % %%" [Num(100.0)];
    ChangeSize Looks Command "change size by %" [Num(10.0)];
    SetColor Looks Command "set color to r % g % b %" [Num(1.0), Num(0.3), Num(0.3)];
    SetOpacity Looks Command "set opacity to % %%" [Num(100.0)];
    Size Looks Value "my size" [];

    Wait Control Command "wait % s" [Num(1.0)];
    Repeat Control Wrap "repeat %" [Num(10.0)];
    Forever Control WrapEnd "forever" [];
    If Control Wrap "if % then" [Bool];
    IfElse Control WrapElse "if % then" [Bool];
    WaitUntil Control Command "wait until %" [Bool];
    RepeatUntil Control Wrap "repeat until %" [Bool];
    Stop Control End "stop %" [Choice(&["this script", "my other scripts", "everything"])];
    WhenClone Control Hat "when I start as a clone" [];
    Clone Control Command "create clone of %" [Target("myself")];
    Delete Control End "delete me" [];

    Touching Sensing Condition "touching %?" [Target("player")];
    KeyDown Sensing Condition "key % pressed?" [Key("Space")];
    Distance Sensing Value "distance to %" [Target("player")];
    Health Sensing Value "health of %" [Target("player")];
    ChangeHealth Sensing Command "change health of % by %" [Target("player"), Num(-10.0)];
    Timer Sensing Value "timer" [];
    ResetTimer Sensing Command "reset timer" [];

    Add Operators Value "% + %" [Num(0.0), Num(0.0)];
    Subtract Operators Value "% - %" [Num(0.0), Num(0.0)];
    Multiply Operators Value "% * %" [Num(0.0), Num(0.0)];
    Divide Operators Value "% / %" [Num(0.0), Num(1.0)];
    Random Operators Value "pick random % to %" [Num(1.0), Num(10.0)];
    Greater Operators Condition "% > %" [Num(0.0), Num(50.0)];
    Less Operators Condition "% < %" [Num(0.0), Num(50.0)];
    Equal Operators Condition "% = %" [Num(0.0), Num(50.0)];
    And Operators Condition "% and %" [Bool, Bool];
    Or Operators Condition "% or %" [Bool, Bool];
    Not Operators Condition "not %" [Bool];
    Join Operators Value "join % %" [Text("score: "), Text("")];
    Modulo Operators Value "% mod %" [Num(0.0), Num(2.0)];
    Round Operators Value "round %" [Num(0.0)];
    Math Operators Value "% of %" [
        Choice(&["abs", "floor", "ceiling", "sqrt", "sin", "cos", "tan"]),
        Num(0.0)
    ];

    Variable Variables Value "%" [Variable];
    SetVariable Variables Command "set % to %" [Variable, Num(0.0)];
    ChangeVariable Variables Command "change % by %" [Variable, Num(1.0)];
}

impl Op {
    /// One sentence for blocks whose label does not say everything.
    pub fn help(self) -> Option<&'static str> {
        Some(match self {
            Self::WhenStart => "Runs once when Play begins, and for objects created during Play.",
            Self::WhenKey => "Runs on a key press and repeats while the key is held.",
            Self::WhenTouch => "Runs each time this object starts touching the target.",
            Self::WhenMessage => "Runs when any object broadcasts this message.",
            Self::BroadcastWait => "Continues after every script that received it has finished.",
            Self::Move => "Along the blue Z axis of the object. Goes through walls.",
            Self::GoToTarget => "Jumps to the nearest object with this name or tag.",
            Self::Glide => "Moves smoothly in a straight line; the script waits meanwhile.",
            Self::Push => "Sets the speed of an object that has a Rigidbody.",
            Self::Say => "Writes to the Console, or to the log in the Player.",
            Self::SetSize => "100 % is the size the object has at the start.",
            Self::SetColor => "Red, green and blue from 0 to 1.",
            Self::Forever => "One round per tick, 60 ticks per second.",
            Self::Repeat => "One round per tick, so 60 rounds take a second.",
            Self::Clone => "Clones start at the block 'when I start as a clone'. At most 300.",
            Self::Delete => "Removes this object until Play ends. The player stays.",
            Self::Touching => "Compares bounding boxes. Takes an object name or a tag.",
            Self::Distance => "Meters to the nearest object with this name or tag.",
            Self::ChangeHealth => "Needs a Health component on the target.",
            Self::Timer => "Seconds since Play began or since 'reset timer'.",
            Self::Random => "Whole numbers between whole limits, fractions otherwise.",
            Self::Variable => "Shared by all objects. Starts at 0 on every Play.",
            _ => return None,
        })
    }
}

/// Label pieces between slots. `%%` is a literal percent sign.
pub fn label_parts(label: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '%' if chars.next_if_eq(&'%').is_some() => parts.last_mut().unwrap().push('%'),
            '%' => parts.push(String::new()),
            c => parts.last_mut().unwrap().push(c),
        }
    }
    parts.iter().map(|p| p.trim().to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_matches_its_slots() {
        for &op in Op::ALL {
            let spec = op.spec();
            assert_eq!(
                label_parts(spec.label).len(),
                spec.slots.len() + 1,
                "{op:?}"
            );
            assert_eq!(Block::new(op).args.len(), spec.slots.len());
            for slot in spec.slots {
                if let Slot::Key(key) = slot {
                    assert!(KEYS.contains(key));
                }
            }
        }
        assert_eq!(label_parts("set size to % %%"), ["set size to", "%"]);
    }

    #[test]
    fn deepest_program_survives_a_file_and_short_ones_are_repaired() {
        let mut block = Block::new(Op::Say).with([1.5.into()]);
        while block.depth() < MAX_DEPTH {
            block = Block::new(Op::If)
                .with([Block::new(Op::Not).into()])
                .body(vec![block]);
        }
        let component = BlocksComponent {
            stacks: vec![Stack {
                at: [1.0, 2.0],
                blocks: vec![Block::new(Op::WhenStart), block],
            }],
            ..Default::default()
        };
        // Scenes add a few levels of their own.
        let wrapped = vec![vec![vec![vec![vec![component]]]]];
        let json = serde_json::to_string(&wrapped).unwrap();
        let back: Vec<Vec<Vec<Vec<Vec<BlocksComponent>>>>> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, wrapped);

        let mut short: Block = serde_json::from_str(r#"{"op":"set_axis","args":["y"]}"#).unwrap();
        short.repair();
        assert_eq!(short.args, ["y".into(), Arg::Num(0.0)]);
        let empty: Block = serde_json::from_str(r#"{"op":"not","args":[null]}"#).unwrap();
        assert_eq!(empty, Block::new(Op::Not));
    }
}
