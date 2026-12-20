//! Deterministic BSP (Binary Space Partitioning) 2D dungeon generator.
//!
//! Produces room-and-corridor dungeons on a tile grid with guaranteed full room
//! connectivity, graph-diameter spawn/boss placement, serialization support, and
//! human-readable ASCII preview rendering.

use std::collections::VecDeque;
use std::fmt;

use glam::IVec2;
use serde::{Deserialize, Serialize};

/// A single cell type in a generated dungeon grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tile {
    /// Impassable solid wall.
    Wall,
    /// Walkable interior room floor.
    Floor,
    /// Walkable corridor floor connecting two rooms.
    Corridor,
    /// Player spawn marker inside the spawn room.
    Spawn,
    /// Boss encounter marker inside the boss room.
    Boss,
}

impl Tile {
    /// Returns `true` if an entity can walk on this tile.
    #[must_use]
    pub const fn is_walkable(self) -> bool {
        !matches!(self, Self::Wall)
    }

    /// Converts this tile into its single-character ASCII preview glyph.
    #[must_use]
    pub const fn to_ascii(self) -> char {
        match self {
            Self::Wall => '#',
            Self::Floor => '.',
            Self::Corridor => ':',
            Self::Spawn => 'S',
            Self::Boss => 'B',
        }
    }
}

/// Semantic role assigned to a generated room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoomKind {
    /// Ordinary dungeon room.
    Standard,
    /// Starting room containing the player spawn tile.
    Spawn,
    /// Terminal room containing the boss tile.
    Boss,
}

/// Axis-aligned rectangular room inside the dungeon grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    /// Unique zero-based room identifier.
    pub id: usize,
    /// Leftmost X coordinate (inclusive).
    pub x: usize,
    /// Topmost Y coordinate (inclusive).
    pub y: usize,
    /// Width in tiles.
    pub width: usize,
    /// Height in tiles.
    pub height: usize,
    /// Semantic role of this room.
    pub kind: RoomKind,
}

impl Room {
    /// Returns the integer center coordinate `(x, y)` of this room.
    #[must_use]
    pub const fn center(&self) -> (usize, usize) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }

    /// Returns the room center as a [`glam::IVec2`].
    #[must_use]
    pub const fn center_ivec2(&self) -> IVec2 {
        let (cx, cy) = self.center();
        IVec2::new(cx as i32, cy as i32)
    }

    /// Returns the floor area of this room in tiles.
    #[must_use]
    pub const fn area(&self) -> usize {
        self.width * self.height
    }

    /// Returns `true` if `(px, py)` lies inside the room's floor rectangle.
    #[must_use]
    pub const fn contains(&self, px: usize, py: usize) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }

    /// Returns `true` if this room overlaps `other` when expanded by `padding`.
    #[must_use]
    pub const fn intersects_with_padding(&self, other: &Self, padding: usize) -> bool {
        self.x < other.x + other.width + padding
            && self.x + self.width + padding > other.x
            && self.y < other.y + other.height + padding
            && self.y + self.height + padding > other.y
    }
}

/// An L-shaped corridor connecting two rooms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corridor {
    /// Source room identifier.
    pub from_room: usize,
    /// Destination room identifier.
    pub to_room: usize,
    /// Starting tile coordinate inside `from_room`.
    pub start: (usize, usize),
    /// Corner bend coordinate where the corridor turns 90 degrees.
    pub bend: (usize, usize),
    /// Ending tile coordinate inside `to_room`.
    pub end: (usize, usize),
}

/// Configuration parameters controlling BSP dungeon generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DungeonConfig {
    /// Total grid width in tiles (includes 1-tile outer wall border on each side).
    pub width: usize,
    /// Total grid height in tiles (includes 1-tile outer wall border on each side).
    pub height: usize,
    /// Minimum BSP leaf dimension before splitting stops.
    pub min_leaf_size: usize,
    /// Target maximum BSP leaf dimension; larger leaves are always split if possible.
    pub max_leaf_size: usize,
    /// Minimum room width/height in tiles.
    pub min_room_size: usize,
    /// Maximum room width/height in tiles.
    pub max_room_size: usize,
    /// Minimum wall margin around each room inside its BSP leaf.
    pub room_padding: usize,
    /// Corridor thickness in tiles (`1..=3`).
    pub corridor_width: usize,
    /// Maximum BSP recursion depth.
    pub max_depth: usize,
    /// Percentage chance (`0..=100`) to add an extra loop corridor between nearby rooms.
    pub extra_loop_chance_percent: u8,
}

impl Default for DungeonConfig {
    fn default() -> Self {
        Self {
            width: 64,
            height: 48,
            min_leaf_size: 10,
            max_leaf_size: 20,
            min_room_size: 5,
            max_room_size: 14,
            room_padding: 1,
            corridor_width: 1,
            max_depth: 6,
            extra_loop_chance_percent: 0,
        }
    }
}

impl DungeonConfig {
    /// Validates configuration invariants before generation.
    pub fn validate(&self) -> Result<(), DungeonError> {
        if self.width < 12 || self.height < 12 {
            return Err(DungeonError::InvalidDimensions {
                width: self.width,
                height: self.height,
            });
        }
        if self.min_leaf_size < 5 || self.max_leaf_size < self.min_leaf_size {
            return Err(DungeonError::InvalidLeafSize {
                min_leaf: self.min_leaf_size,
                max_leaf: self.max_leaf_size,
            });
        }
        if self.min_room_size < 3 || self.max_room_size < self.min_room_size {
            return Err(DungeonError::InvalidRoomSize {
                min_room: self.min_room_size,
                max_room: self.max_room_size,
            });
        }
        if self.corridor_width == 0 || self.corridor_width > 3 {
            return Err(DungeonError::InvalidCorridorWidth(self.corridor_width));
        }
        Ok(())
    }
}

/// Errors returned when dungeon configuration or generation fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DungeonError {
    /// Grid dimensions are too small to host multiple rooms and border walls.
    InvalidDimensions { width: usize, height: usize },
    /// Leaf size bounds are invalid.
    InvalidLeafSize { min_leaf: usize, max_leaf: usize },
    /// Room size bounds are invalid.
    InvalidRoomSize { min_room: usize, max_room: usize },
    /// Corridor width is outside the supported range `1..=3`.
    InvalidCorridorWidth(usize),
    /// Fewer than two rooms were produced, so distinct spawn and boss rooms cannot be placed.
    InsufficientRooms(usize),
}

impl fmt::Display for DungeonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { width, height } => {
                write!(
                    f,
                    "invalid dungeon dimensions {width}x{height} (minimum is 12x12)"
                )
            }
            Self::InvalidLeafSize { min_leaf, max_leaf } => {
                write!(
                    f,
                    "invalid leaf size range {min_leaf}..={max_leaf} (min must be >= 5 and <= max)"
                )
            }
            Self::InvalidRoomSize { min_room, max_room } => {
                write!(
                    f,
                    "invalid room size range {min_room}..={max_room} (min must be >= 3 and <= max)"
                )
            }
            Self::InvalidCorridorWidth(w) => {
                write!(f, "invalid corridor width {w} (must be in 1..=3)")
            }
            Self::InsufficientRooms(count) => {
                write!(
                    f,
                    "generated only {count} room(s); at least 2 are required for spawn and boss"
                )
            }
        }
    }
}

impl std::error::Error for DungeonError {}

/// A fully generated 2D dungeon layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dungeon {
    /// Deterministic seed used to generate this dungeon.
    pub seed: u64,
    /// Grid width in tiles.
    pub width: usize,
    /// Grid height in tiles.
    pub height: usize,
    /// Row-major tile grid (`y * width + x`).
    pub tiles: Vec<Tile>,
    /// All carved rooms in creation order.
    pub rooms: Vec<Room>,
    /// All carved corridors connecting rooms.
    pub corridors: Vec<Corridor>,
    /// Identifier of the room containing `spawn_pos`.
    pub spawn_room_id: usize,
    /// Identifier of the room containing `boss_pos`.
    pub boss_room_id: usize,
    /// Tile coordinate of the player spawn point.
    pub spawn_pos: (usize, usize),
    /// Tile coordinate of the boss encounter point.
    pub boss_pos: (usize, usize),
}

impl Dungeon {
    /// Returns the tile at `(x, y)`, or `None` if out of bounds.
    #[must_use]
    pub fn tile(&self, x: usize, y: usize) -> Option<Tile> {
        if x < self.width && y < self.height {
            self.tiles.get(y * self.width + x).copied()
        } else {
            None
        }
    }

    /// Sets the tile at `(x, y)`. Returns `false` if out of bounds.
    pub fn set_tile(&mut self, x: usize, y: usize, tile: Tile) -> bool {
        if x < self.width && y < self.height {
            self.tiles[y * self.width + x] = tile;
            true
        } else {
            false
        }
    }

    /// Returns `true` if `(x, y)` is in bounds and walkable.
    #[must_use]
    pub fn is_walkable(&self, x: usize, y: usize) -> bool {
        self.tile(x, y).is_some_and(Tile::is_walkable)
    }

    /// Looks up a room by its identifier.
    #[must_use]
    pub fn room(&self, id: usize) -> Option<&Room> {
        self.rooms.get(id)
    }

    /// Returns the spawn room.
    #[must_use]
    pub fn spawn_room(&self) -> &Room {
        &self.rooms[self.spawn_room_id]
    }

    /// Returns the boss room.
    #[must_use]
    pub fn boss_room(&self) -> &Room {
        &self.rooms[self.boss_room_id]
    }

    /// Counts all walkable (non-wall) tiles in the grid.
    #[must_use]
    pub fn walkable_tile_count(&self) -> usize {
        self.tiles.iter().filter(|t| t.is_walkable()).count()
    }

    /// Renders the dungeon as a newline-separated ASCII preview string.
    #[must_use]
    pub fn to_ascii(&self) -> String {
        let mut out = String::with_capacity((self.width + 1) * self.height);
        for y in 0..self.height {
            let row_start = y * self.width;
            for x in 0..self.width {
                out.push(self.tiles[row_start + x].to_ascii());
            }
            if y + 1 < self.height {
                out.push('\n');
            }
        }
        out
    }

    /// Computes a full BFS distance map from `start` over walkable tiles.
    ///
    /// Unreachable tiles and walls contain `None`.
    #[must_use]
    pub fn bfs_distances(&self, start: (usize, usize)) -> Vec<Option<usize>> {
        let mut dist = vec![None; self.width * self.height];
        if !self.is_walkable(start.0, start.1) {
            return dist;
        }
        let mut queue = VecDeque::new();
        dist[start.1 * self.width + start.0] = Some(0);
        queue.push_back(start);

        while let Some((cx, cy)) = queue.pop_front() {
            let cur_dist = dist[cy * self.width + cx].unwrap_or(0);
            for (nx, ny) in self.cardinal_neighbors(cx, cy) {
                let idx = ny * self.width + nx;
                if dist[idx].is_none() && self.tiles[idx].is_walkable() {
                    dist[idx] = Some(cur_dist + 1);
                    queue.push_back((nx, ny));
                }
            }
        }
        dist
    }

    /// Computes the shortest 4-connected walkable distance between `start` and `goal`.
    #[must_use]
    pub fn bfs_distance(&self, start: (usize, usize), goal: (usize, usize)) -> Option<usize> {
        if goal.0 >= self.width || goal.1 >= self.height {
            return None;
        }
        self.bfs_distances(start)[goal.1 * self.width + goal.0]
    }

    /// Verifies via BFS from `spawn_pos` that every room center and `boss_pos` are reachable.
    #[must_use]
    pub fn is_fully_connected(&self) -> bool {
        if self.rooms.is_empty() {
            return false;
        }
        let dist = self.bfs_distances(self.spawn_pos);
        if dist[self.boss_pos.1 * self.width + self.boss_pos.0].is_none() {
            return false;
        }
        self.rooms.iter().all(|room| {
            let (cx, cy) = room.center();
            dist[cy * self.width + cx].is_some()
        })
    }

    fn cardinal_neighbors(&self, x: usize, y: usize) -> impl Iterator<Item = (usize, usize)> {
        let mut buf = [(0usize, 0usize); 4];
        let mut len = 0;
        if x > 0 {
            buf[len] = (x - 1, y);
            len += 1;
        }
        if x + 1 < self.width {
            buf[len] = (x + 1, y);
            len += 1;
        }
        if y > 0 {
            buf[len] = (x, y - 1);
            len += 1;
        }
        if y + 1 < self.height {
            buf[len] = (x, y + 1);
            len += 1;
        }
        buf.into_iter().take(len)
    }
}

/// Generates a deterministic 2D BSP room-and-corridor dungeon.
///
/// The generator guarantees:
/// - Outer 1-tile border walls are always intact.
/// - Every room is connected into a single walkable component via L-shaped corridors.
/// - Spawn and boss rooms are distinct and placed via a double-BFS diameter heuristic.
pub fn generate_dungeon(seed: u64, config: &DungeonConfig) -> Result<Dungeon, DungeonError> {
    config.validate()?;

    let mut rng = SplitMix64::new(seed);
    let root_rect = Rect {
        x: 1,
        y: 1,
        width: config.width - 2,
        height: config.height - 2,
    };

    let mut nodes = Vec::new();
    let root_id = build_bsp_tree(&mut nodes, root_rect, 0, config, &mut rng);

    let mut rooms = Vec::new();
    carve_leaf_rooms(&mut nodes, root_id, config, &mut rng, &mut rooms);

    if rooms.len() < 2 {
        return Err(DungeonError::InsufficientRooms(rooms.len()));
    }

    let mut tiles = vec![Tile::Wall; config.width * config.height];
    for room in &rooms {
        for y in room.y..room.y + room.height {
            for x in room.x..room.x + room.width {
                tiles[y * config.width + x] = Tile::Floor;
            }
        }
    }

    let mut corridors = Vec::new();
    connect_bsp_subtrees(
        &nodes,
        root_id,
        &rooms,
        config,
        &mut rng,
        &mut corridors,
        &mut tiles,
    );

    if config.extra_loop_chance_percent > 0 && rooms.len() > 2 {
        add_extra_loops(config, &rooms, &mut rng, &mut corridors, &mut tiles);
    }

    let mut dungeon = Dungeon {
        seed,
        width: config.width,
        height: config.height,
        tiles,
        rooms,
        corridors,
        spawn_room_id: 0,
        boss_room_id: 1,
        spawn_pos: (0, 0),
        boss_pos: (0, 0),
    };

    place_spawn_and_boss(&mut dungeon);

    Ok(dungeon)
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

#[derive(Debug)]
struct BspNode {
    rect: Rect,
    left: Option<usize>,
    right: Option<usize>,
    room_id: Option<usize>,
}

fn build_bsp_tree(
    nodes: &mut Vec<BspNode>,
    rect: Rect,
    depth: usize,
    config: &DungeonConfig,
    rng: &mut SplitMix64,
) -> usize {
    let node_id = nodes.len();
    nodes.push(BspNode {
        rect,
        left: None,
        right: None,
        room_id: None,
    });

    if depth >= config.max_depth {
        return node_id;
    }

    let can_split_h = rect.height >= config.min_leaf_size * 2;
    let can_split_v = rect.width >= config.min_leaf_size * 2;
    if !can_split_h && !can_split_v {
        return node_id;
    }

    let must_split = rect.width > config.max_leaf_size || rect.height > config.max_leaf_size;
    if !must_split && rng.gen_range_usize(0, 100) < 15 {
        return node_id;
    }

    let split_horizontal = if can_split_h && can_split_v {
        if rect.width * 4 >= rect.height * 5 {
            false
        } else if rect.height * 4 >= rect.width * 5 {
            true
        } else {
            rng.gen_bool()
        }
    } else {
        can_split_h
    };

    let (left_rect, right_rect) = if split_horizontal {
        let min_split = config.min_leaf_size;
        let max_split = rect.height - config.min_leaf_size;
        let split = rng.gen_range_inclusive(min_split, max_split);
        (
            Rect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: split,
            },
            Rect {
                x: rect.x,
                y: rect.y + split,
                width: rect.width,
                height: rect.height - split,
            },
        )
    } else {
        let min_split = config.min_leaf_size;
        let max_split = rect.width - config.min_leaf_size;
        let split = rng.gen_range_inclusive(min_split, max_split);
        (
            Rect {
                x: rect.x,
                y: rect.y,
                width: split,
                height: rect.height,
            },
            Rect {
                x: rect.x + split,
                y: rect.y,
                width: rect.width - split,
                height: rect.height,
            },
        )
    };

    let left_id = build_bsp_tree(nodes, left_rect, depth + 1, config, rng);
    let right_id = build_bsp_tree(nodes, right_rect, depth + 1, config, rng);
    nodes[node_id].left = Some(left_id);
    nodes[node_id].right = Some(right_id);

    node_id
}

fn carve_leaf_rooms(
    nodes: &mut [BspNode],
    node_id: usize,
    config: &DungeonConfig,
    rng: &mut SplitMix64,
    rooms: &mut Vec<Room>,
) {
    let left = nodes[node_id].left;
    let right = nodes[node_id].right;

    if let (Some(l), Some(r)) = (left, right) {
        carve_leaf_rooms(nodes, l, config, rng, rooms);
        carve_leaf_rooms(nodes, r, config, rng, rooms);
        return;
    }

    let rect = nodes[node_id].rect;
    let pad = config
        .room_padding
        .min(rect.width.saturating_sub(3) / 2)
        .min(rect.height.saturating_sub(3) / 2);

    let avail_w = rect.width.saturating_sub(pad * 2);
    let avail_h = rect.height.saturating_sub(pad * 2);
    if avail_w < 3 || avail_h < 3 {
        return;
    }

    let min_w = config.min_room_size.clamp(3, avail_w);
    let max_w = config.max_room_size.clamp(min_w, avail_w);
    let min_h = config.min_room_size.clamp(3, avail_h);
    let max_h = config.max_room_size.clamp(min_h, avail_h);

    let room_w = rng.gen_range_inclusive(min_w, max_w);
    let room_h = rng.gen_range_inclusive(min_h, max_h);

    let max_offset_x = avail_w - room_w;
    let max_offset_y = avail_h - room_h;
    let offset_x = rng.gen_range_inclusive(0, max_offset_x);
    let offset_y = rng.gen_range_inclusive(0, max_offset_y);

    let room_id = rooms.len();
    rooms.push(Room {
        id: room_id,
        x: rect.x + pad + offset_x,
        y: rect.y + pad + offset_y,
        width: room_w,
        height: room_h,
        kind: RoomKind::Standard,
    });
    nodes[node_id].room_id = Some(room_id);
}

fn collect_room_ids(nodes: &[BspNode], node_id: usize, out: &mut Vec<usize>) {
    if let Some(room_id) = nodes[node_id].room_id {
        out.push(room_id);
    }
    if let Some(left) = nodes[node_id].left {
        collect_room_ids(nodes, left, out);
    }
    if let Some(right) = nodes[node_id].right {
        collect_room_ids(nodes, right, out);
    }
}

fn connect_bsp_subtrees(
    nodes: &[BspNode],
    node_id: usize,
    rooms: &[Room],
    config: &DungeonConfig,
    rng: &mut SplitMix64,
    corridors: &mut Vec<Corridor>,
    tiles: &mut [Tile],
) {
    let (Some(left), Some(right)) = (nodes[node_id].left, nodes[node_id].right) else {
        return;
    };

    connect_bsp_subtrees(nodes, left, rooms, config, rng, corridors, tiles);
    connect_bsp_subtrees(nodes, right, rooms, config, rng, corridors, tiles);

    let mut left_rooms = Vec::new();
    let mut right_rooms = Vec::new();
    collect_room_ids(nodes, left, &mut left_rooms);
    collect_room_ids(nodes, right, &mut right_rooms);

    if left_rooms.is_empty() || right_rooms.is_empty() {
        return;
    }

    // Connect the closest pair of rooms between left and right subtrees.
    let mut best_pair = (left_rooms[0], right_rooms[0]);
    let mut best_dist = usize::MAX;
    for &l_id in &left_rooms {
        let lc = rooms[l_id].center();
        for &r_id in &right_rooms {
            let rc = rooms[r_id].center();
            let d = manhattan_distance(lc, rc);
            if d < best_dist {
                best_dist = d;
                best_pair = (l_id, r_id);
            }
        }
    }

    let corridor = carve_corridor(
        &rooms[best_pair.0],
        &rooms[best_pair.1],
        config.width,
        config.height,
        config.corridor_width,
        rng.gen_bool(),
        tiles,
    );
    corridors.push(corridor);
}

fn add_extra_loops(
    config: &DungeonConfig,
    rooms: &[Room],
    rng: &mut SplitMix64,
    corridors: &mut Vec<Corridor>,
    tiles: &mut [Tile],
) {
    let chance = usize::from(config.extra_loop_chance_percent.min(100));
    for i in 0..rooms.len() {
        if rng.gen_range_usize(0, 100) >= chance {
            continue;
        }
        let mut nearest = None;
        let mut nearest_dist = usize::MAX;
        let ci = rooms[i].center();
        for (j, room) in rooms.iter().enumerate() {
            if i == j {
                continue;
            }
            let already_connected = corridors.iter().any(|c| {
                (c.from_room == i && c.to_room == j) || (c.from_room == j && c.to_room == i)
            });
            if already_connected {
                continue;
            }
            let d = manhattan_distance(ci, room.center());
            if d < nearest_dist {
                nearest_dist = d;
                nearest = Some(j);
            }
        }
        if let Some(j) = nearest {
            let corridor = carve_corridor(
                &rooms[i],
                &rooms[j],
                config.width,
                config.height,
                config.corridor_width,
                rng.gen_bool(),
                tiles,
            );
            corridors.push(corridor);
        }
    }
}

fn carve_corridor(
    from: &Room,
    to: &Room,
    grid_width: usize,
    grid_height: usize,
    corridor_width: usize,
    horizontal_first: bool,
    tiles: &mut [Tile],
) -> Corridor {
    let start = from.center();
    let end = to.center();
    let bend = if horizontal_first {
        (end.0, start.1)
    } else {
        (start.0, end.1)
    };

    carve_line(start, bend, grid_width, grid_height, corridor_width, tiles);
    carve_line(bend, end, grid_width, grid_height, corridor_width, tiles);

    Corridor {
        from_room: from.id,
        to_room: to.id,
        start,
        bend,
        end,
    }
}

fn carve_line(
    a: (usize, usize),
    b: (usize, usize),
    grid_width: usize,
    grid_height: usize,
    width: usize,
    tiles: &mut [Tile],
) {
    let max_x = grid_width.saturating_sub(2);
    let max_y = grid_height.saturating_sub(2);

    if a.1 == b.1 {
        let (x0, x1) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        for x in x0..=x1 {
            for dy in 0..width {
                let y = (a.1 + dy).clamp(1, max_y);
                let cx = x.clamp(1, max_x);
                let idx = y * grid_width + cx;
                if tiles[idx] == Tile::Wall {
                    tiles[idx] = Tile::Corridor;
                }
            }
        }
    } else {
        let (y0, y1) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
        for y in y0..=y1 {
            for dx in 0..width {
                let x = (a.0 + dx).clamp(1, max_x);
                let cy = y.clamp(1, max_y);
                let idx = cy * grid_width + x;
                if tiles[idx] == Tile::Wall {
                    tiles[idx] = Tile::Corridor;
                }
            }
        }
    }
}

/// Uses a double-BFS diameter heuristic to place spawn and boss rooms far apart.
fn place_spawn_and_boss(dungeon: &mut Dungeon) {
    let initial_center = dungeon.rooms[0].center();
    let dist_from_zero = dungeon.bfs_distances(initial_center);

    let spawn_room_id = farthest_room(&dungeon.rooms, &dist_from_zero, dungeon.width, None);
    let spawn_pos = dungeon.rooms[spawn_room_id].center();

    let dist_from_spawn = dungeon.bfs_distances(spawn_pos);
    let boss_room_id = farthest_room(
        &dungeon.rooms,
        &dist_from_spawn,
        dungeon.width,
        Some(spawn_room_id),
    );
    let boss_pos = dungeon.rooms[boss_room_id].center();

    dungeon.rooms[spawn_room_id].kind = RoomKind::Spawn;
    dungeon.rooms[boss_room_id].kind = RoomKind::Boss;
    dungeon.spawn_room_id = spawn_room_id;
    dungeon.boss_room_id = boss_room_id;
    dungeon.spawn_pos = spawn_pos;
    dungeon.boss_pos = boss_pos;

    dungeon.set_tile(spawn_pos.0, spawn_pos.1, Tile::Spawn);
    dungeon.set_tile(boss_pos.0, boss_pos.1, Tile::Boss);
}

fn farthest_room(
    rooms: &[Room],
    distances: &[Option<usize>],
    grid_width: usize,
    exclude: Option<usize>,
) -> usize {
    let mut best_id = 0;
    let mut best_dist = 0;
    let mut found = false;

    for room in rooms {
        if exclude == Some(room.id) {
            continue;
        }
        let (cx, cy) = room.center();
        let d = distances[cy * grid_width + cx].unwrap_or(0);
        if !found || d > best_dist {
            best_dist = d;
            best_id = room.id;
            found = true;
        }
    }
    best_id
}

const fn manhattan_distance(a: (usize, usize), b: (usize, usize)) -> usize {
    a.0.abs_diff(b.0) + a.1.abs_diff(b.1)
}

/// Fast, deterministic SplitMix64 PRNG with zero external dependencies.
#[derive(Debug, Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn gen_range_usize(&mut self, min: usize, max_exclusive: usize) -> usize {
        if max_exclusive <= min + 1 {
            return min;
        }
        let span = (max_exclusive - min) as u64;
        min + (self.next_u64() % span) as usize
    }

    fn gen_range_inclusive(&mut self, min: usize, max_inclusive: usize) -> usize {
        if max_inclusive <= min {
            return min;
        }
        let span = (max_inclusive - min) as u64 + 1;
        min + (self.next_u64() % span) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_for_same_seed() {
        let config = DungeonConfig::default();
        let a = generate_dungeon(42, &config).unwrap();
        let b = generate_dungeon(42, &config).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn different_seeds_produce_different_layouts() {
        let config = DungeonConfig::default();
        let a = generate_dungeon(1, &config).unwrap();
        let b = generate_dungeon(2, &config).unwrap();
        assert_ne!(a.tiles, b.tiles);
    }

    #[test]
    fn full_connectivity_across_many_seeds() {
        let config = DungeonConfig::default();
        for seed in 0..32 {
            let dungeon = generate_dungeon(seed, &config).unwrap();
            assert!(
                dungeon.rooms.len() >= 2,
                "seed {seed} produced fewer than 2 rooms"
            );
            assert!(
                dungeon.is_fully_connected(),
                "seed {seed} produced a disconnected dungeon:\n{}",
                dungeon.to_ascii()
            );
            assert!(
                dungeon
                    .bfs_distance(dungeon.spawn_pos, dungeon.boss_pos)
                    .is_some()
            );
        }
    }

    #[test]
    fn spawn_and_boss_are_placed_correctly() {
        let config = DungeonConfig::default();
        let dungeon = generate_dungeon(1337, &config).unwrap();

        assert_ne!(dungeon.spawn_room_id, dungeon.boss_room_id);
        assert_eq!(dungeon.spawn_room().kind, RoomKind::Spawn);
        assert_eq!(dungeon.boss_room().kind, RoomKind::Boss);
        assert_eq!(
            dungeon.tile(dungeon.spawn_pos.0, dungeon.spawn_pos.1),
            Some(Tile::Spawn)
        );
        assert_eq!(
            dungeon.tile(dungeon.boss_pos.0, dungeon.boss_pos.1),
            Some(Tile::Boss)
        );
        assert!(
            dungeon
                .spawn_room()
                .contains(dungeon.spawn_pos.0, dungeon.spawn_pos.1)
        );
        assert!(
            dungeon
                .boss_room()
                .contains(dungeon.boss_pos.0, dungeon.boss_pos.1)
        );
        assert_eq!(
            dungeon
                .rooms
                .iter()
                .filter(|r| r.kind == RoomKind::Spawn)
                .count(),
            1
        );
        assert_eq!(
            dungeon
                .rooms
                .iter()
                .filter(|r| r.kind == RoomKind::Boss)
                .count(),
            1
        );
    }

    #[test]
    fn rooms_do_not_overlap_and_borders_are_solid() {
        let config = DungeonConfig::default();
        for seed in 10..20 {
            let dungeon = generate_dungeon(seed, &config).unwrap();

            for x in 0..dungeon.width {
                assert_eq!(dungeon.tile(x, 0), Some(Tile::Wall));
                assert_eq!(dungeon.tile(x, dungeon.height - 1), Some(Tile::Wall));
            }
            for y in 0..dungeon.height {
                assert_eq!(dungeon.tile(0, y), Some(Tile::Wall));
                assert_eq!(dungeon.tile(dungeon.width - 1, y), Some(Tile::Wall));
            }

            for i in 0..dungeon.rooms.len() {
                for j in (i + 1)..dungeon.rooms.len() {
                    assert!(
                        !dungeon.rooms[i].intersects_with_padding(&dungeon.rooms[j], 0),
                        "seed {seed}: rooms {i} and {j} overlap"
                    );
                }
            }
        }
    }

    #[test]
    fn ascii_preview_matches_dimensions_and_markers() {
        let config = DungeonConfig {
            width: 36,
            height: 24,
            min_leaf_size: 8,
            max_leaf_size: 16,
            min_room_size: 4,
            max_room_size: 10,
            ..DungeonConfig::default()
        };
        let dungeon = generate_dungeon(99, &config).unwrap();
        let ascii = dungeon.to_ascii();
        let lines: Vec<&str> = ascii.lines().collect();

        assert_eq!(lines.len(), dungeon.height);
        for line in lines {
            assert_eq!(line.len(), dungeon.width);
        }
        assert_eq!(ascii.matches('S').count(), 1);
        assert_eq!(ascii.matches('B').count(), 1);
        assert!(ascii.contains('#'));
        assert!(ascii.contains('.'));
        assert!(ascii.contains(':'));
    }

    #[test]
    fn extra_loops_and_wide_corridors_remain_valid() {
        let config = DungeonConfig {
            width: 56,
            height: 40,
            corridor_width: 2,
            extra_loop_chance_percent: 60,
            ..DungeonConfig::default()
        };
        let dungeon = generate_dungeon(777, &config).unwrap();
        assert!(dungeon.is_fully_connected());
        assert!(dungeon.corridors.len() >= dungeon.rooms.len() - 1);
        assert!(dungeon.walkable_tile_count() > 0);
        for x in 0..dungeon.width {
            assert_eq!(dungeon.tile(x, 0), Some(Tile::Wall));
            assert_eq!(dungeon.tile(x, dungeon.height - 1), Some(Tile::Wall));
        }
    }

    #[test]
    fn config_validation_rejects_invalid_inputs() {
        assert!(matches!(
            generate_dungeon(
                0,
                &DungeonConfig {
                    width: 8,
                    height: 8,
                    ..DungeonConfig::default()
                }
            ),
            Err(DungeonError::InvalidDimensions { .. })
        ));
        assert!(matches!(
            generate_dungeon(
                0,
                &DungeonConfig {
                    min_leaf_size: 12,
                    max_leaf_size: 8,
                    ..DungeonConfig::default()
                }
            ),
            Err(DungeonError::InvalidLeafSize { .. })
        ));
        assert!(matches!(
            generate_dungeon(
                0,
                &DungeonConfig {
                    min_room_size: 2,
                    ..DungeonConfig::default()
                }
            ),
            Err(DungeonError::InvalidRoomSize { .. })
        ));
        assert!(matches!(
            generate_dungeon(
                0,
                &DungeonConfig {
                    corridor_width: 0,
                    ..DungeonConfig::default()
                }
            ),
            Err(DungeonError::InvalidCorridorWidth(0))
        ));
    }

    #[test]
    fn serde_round_trip_preserves_dungeon() {
        let config = DungeonConfig {
            width: 32,
            height: 24,
            min_leaf_size: 8,
            max_leaf_size: 14,
            min_room_size: 4,
            max_room_size: 9,
            ..DungeonConfig::default()
        };
        let dungeon = generate_dungeon(2026, &config).unwrap();
        let json = serde_json::to_string(&dungeon).unwrap();
        let decoded: Dungeon = serde_json::from_str(&json).unwrap();
        assert_eq!(dungeon, decoded);
    }
}
