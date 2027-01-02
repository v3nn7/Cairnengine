//! Scratch-like editor for the block scripts of one object: drag blocks from the palette,
//! snap them together, drop them back on the palette to delete them.
mod layout;
mod program;
mod skin;

use cairn_components::comp_blocks::{
    Arg, Block, BlocksComponent, Category, KEYS, Op, Shape, Slot, Stack, TARGETS,
};
use cairn_rimgui::selectable;
use layout::{Scene, Zone};
use program::{Path, Step};
use rimgui::{
    ButtonFlags, Context, DrawFlags, DrawList, FocusedFlags, HoveredFlags, InputTextFlags, Key,
    MouseButton, Rect, Vec2, button, im_col32, input_text_ex, invisible_button, menu_item,
    small_button, text_disabled,
};
use std::borrow::Cow;

pub use program::example;
use skin::{BACKGROUND, GLOW};

const CATEGORIES: f32 = 84.0;
const PALETTE: f32 = 264.0;
/// The palette shows its blocks a little smaller than the board at 100 %.
const SHELF: f32 = 0.86;
const SHELF_X: f32 = 14.0;
const SHELF_TOP: f32 = 44.0;
const SHELF_GAP: f32 = 14.0;
const SNAP: f32 = 30.0;
const MIN_ZOOM: f32 = 0.4;
const MAX_ZOOM: f32 = 1.6;
/// Pointer travel that still counts as a click.
const CLICK: f32 = 4.0;
const RAIL: u32 = im_col32(28, 28, 32, 255);
const PANEL: u32 = im_col32(34, 34, 38, 255);
const LINE: u32 = im_col32(50, 50, 54, 255);
const LABEL: u32 = im_col32(232, 232, 238, 255);
const HOVER: u32 = im_col32(255, 255, 255, 120);
const MUTED: u32 = im_col32(181, 181, 187, 255);
const MENU: &str = "##block_menu";
const PICK: &str = "##block_pick";

#[derive(Default)]
pub struct BlockEditor {
    owner: Option<u64>,
    category: usize,
    pan: Vec2,
    zoom: f32,
    scroll: f32,
    search: String,
    selected: Option<Path>,
    /// Survives a change of object, so scripts can be copied between objects.
    clipboard: Vec<Block>,
    gesture: Gesture,
    edit: Option<Edit>,
    menu: Option<Path>,
    pick: Option<(Path, usize, Slot)>,
    custom: String,
    /// Stops the click that closed a popup or a text field from grabbing a block.
    busy: bool,
}
#[derive(Default)]
enum Gesture {
    #[default]
    None,
    Pan(MouseButton),
    /// Pressed on a block; becomes a drag once the pointer moves.
    Press {
        zone: Zone,
        start: Vec2,
        grab: Vec2,
    },
    Drag {
        /// The program without the blocks in hand.
        rest: Vec<Stack>,
        held: Vec<Block>,
        grab: Vec2,
        /// Set while a palette block has only been clicked, not dragged.
        clicked: Option<Vec2>,
    },
}
struct Edit {
    path: Path,
    slot: usize,
    text: String,
    focus: bool,
}
enum Drop {
    Gap(Path),
    Slot(Path, usize),
}

impl BlockEditor {
    /// Returns the new component after an edit. A drag counts as one edit, when it ends.
    /// `names` are the objects offered as targets.
    pub fn show(
        &mut self,
        ctx: &mut Context,
        owner: u64,
        blocks: &BlocksComponent,
        names: &[String],
    ) -> Option<BlocksComponent> {
        if self.owner != Some(owner) {
            *self = Self {
                owner: Some(owner),
                category: self.category,
                zoom: if self.zoom > 0.0 { self.zoom } else { 1.0 },
                clipboard: std::mem::take(&mut self.clipboard),
                search: std::mem::take(&mut self.search),
                pan: Vec2::new(24.0, 24.0),
                ..Self::default()
            };
        }
        let mut stacks = blocks.stacks.clone();
        let mut changed = self.toolbar(ctx, &mut stacks);

        let area = Rect::from_pos_size(ctx.get_cursor_screen_pos(), ctx.get_content_region_avail());
        if area.size().x < CATEGORIES + PALETTE + 60.0 || area.size().y < 60.0 {
            text_disabled(ctx, "Enlarge this panel to edit blocks.");
            self.gesture = Gesture::None;
        } else {
            changed |= self.canvas(ctx, area, &mut stacks, names);
        }
        (changed && stacks != blocks.stacks).then(|| BlocksComponent {
            stacks,
            ..blocks.clone()
        })
    }

    fn toolbar(&mut self, ctx: &mut Context, stacks: &mut Vec<Stack>) -> bool {
        ctx.set_next_item_width(170.0);
        rimgui::input_text_hint(ctx, "##block_search", "Find a block", &mut self.search, 40);
        let mut changed = false;
        ctx.same_line();
        text_disabled(ctx, "Examples:");
        for name in ["Spin", "Hover", "Coin"] {
            ctx.same_line();
            if small_button(ctx, &format!("{name}##block_example")) {
                let y = bottom(ctx, stacks);
                stacks.push(Stack {
                    at: [0.0, y],
                    blocks: example(name),
                });
                changed = true;
            }
        }
        ctx.same_line();
        if small_button(ctx, "Tidy up##blocks") {
            changed |= tidy(ctx, stacks);
            self.pan = Vec2::new(24.0, 24.0);
        }
        ctx.same_line();
        if small_button(ctx, &format!("{:.0}%##block_zoom", self.zoom * 100.0)) {
            self.zoom = 1.0;
            let first = stacks.first().map_or([0.0; 2], |s| s.at);
            self.pan = Vec2::new(24.0, 24.0) - Vec2::from(first);
        }
        if ctx.is_item_hovered(HoveredFlags::NONE) {
            rimgui::set_tooltip(ctx, "Ctrl + wheel zooms. Click to reset the view.");
        }
        ctx.same_line();
        text_disabled(ctx, "Keys: ?");
        if ctx.is_item_hovered(HoveredFlags::NONE) {
            rimgui::set_tooltip(
                ctx,
                "Click a palette block: add it after the selected one\n\
                 Drag: move with everything below, Ctrl + drag: one block\n\
                 Delete: remove the selected block\n\
                 Ctrl + C, X, V, D: copy, cut, paste, duplicate\n\
                 Ctrl + Z, Y: undo, redo\n\
                 Drag the background or use the wheel to move the view",
            );
        }
        changed
    }

    /// Palette content: one category, or every block that matches the search.
    fn shelf_ops(&self) -> Vec<Op> {
        let query = self.search.trim().to_lowercase();
        let matches = |op: &&Op| {
            let spec = op.spec();
            if query.is_empty() {
                return spec.category == Category::ALL[self.category];
            }
            let text = format!("{} {}", spec.label.replace('%', ""), spec.category.label());
            let text = text.to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        };
        Op::ALL.iter().filter(matches).copied().collect()
    }

    fn canvas(
        &mut self,
        ctx: &mut Context,
        area: Rect,
        stacks: &mut Vec<Stack>,
        names: &[String],
    ) -> bool {
        let list_x = area.min.x + CATEGORIES;
        let palette = Rect::new(area.min, Vec2::new(list_x + PALETTE, area.max.y));
        let board = Rect::new(Vec2::new(palette.max.x, area.min.y), area.max);
        let mouse = ctx.io.mouse_pos;
        // Blocks are laid out at full size and scaled around the corner of the board.
        let zoom = self.zoom;
        let point = board.min + (mouse - board.min) * (1.0 / zoom);
        let origin = board.min + self.pan;

        // Layout of what is visible now, including a drag in progress.
        let drop = self.drop_at(ctx, origin, palette.contains(mouse), point);
        let mut ghost = None;
        let shown = match (&self.gesture, &drop) {
            (Gesture::Drag { rest, held, .. }, Some(Drop::Gap(path))) => {
                // Make room and show where the blocks in hand would land.
                let mut with = rest.clone();
                program::insert(&mut with, path, held.clone());
                ghost = Some((path.clone(), held.len()));
                Cow::Owned(with)
            }
            (Gesture::Drag { rest, .. }, _) => Cow::Borrowed(rest),
            _ => Cow::Borrowed(&*stacks),
        };
        let list = ctx.current_window().draw_list_idx;
        let fonts = &ctx.fonts;
        let mut scene = Scene::new(fonts);
        scene.ghost = ghost;
        for (i, stack) in shown.iter().enumerate() {
            scene.stack(&stack.blocks, origin + Vec2::from(stack.at), Some(i));
        }
        let corner = Vec2::new(list_x, area.min.y);
        let ops = self.shelf_ops();
        let shelf = |scroll: f32| {
            let mut scene = Scene::new(fonts);
            let mut items = Vec::new();
            let mut y = (SHELF_TOP - scroll) / SHELF;
            for &op in &ops {
                let block = Block::new(op);
                let at = Vec2::new(SHELF_X / SHELF, y);
                let size = scene.size(&block);
                scene.stack(std::slice::from_ref(&block), corner + at, None);
                items.push((Rect::from_pos_size(corner + at * SHELF, size * SHELF), op));
                y += size.y + SHELF_GAP;
            }
            (scene, items, y * SHELF + scroll)
        };
        let (mut goods, mut items, height) = shelf(self.scroll);
        let overflow = (height - area.size().y).max(0.0);
        if self.scroll > overflow {
            self.scroll = overflow;
            (goods, items, _) = shelf(overflow);
        }

        // Boards first, then the palette, then the blocks in hand on top.
        let dl = &mut ctx.draw_lists[list];
        dl.push_clip_rect(board.min, board.max, true);
        dl.add_rect_filled(board.min, board.max, BACKGROUND);
        let grid = 28.0 * zoom;
        let mut dot = Vec2::new(
            board.min.x + (self.pan.x * zoom).rem_euclid(grid),
            board.min.y + (self.pan.y * zoom).rem_euclid(grid),
        );
        while dot.y < board.max.y {
            let mut x = dot.x;
            while x < board.max.x {
                let at = Vec2::new(x, dot.y);
                dl.add_rect_filled(at, at + Vec2::new(2.0, 2.0), im_col32(47, 47, 51, 255));
                x += grid;
            }
            dot.y += grid;
        }
        let first = dl.vtx_buffer.len();
        scene.paint(dl);
        let edge_of = |path: &Path| {
            let found = scene.outlines.iter().find(|(p, _)| p == path);
            found.map(|(_, edge)| edge.as_slice())
        };
        if matches!(self.gesture, Gesture::None)
            && board.contains(mouse)
            && let Some((_, Zone::Block(path) | Zone::Slot(path, ..))) = scene.hit(point)
            && let Some(edge) = edge_of(path)
        {
            dl.add_polyline(edge, HOVER, DrawFlags::CLOSED, 1.5);
        }
        if let Some(edge) = self.selected.as_ref().and_then(edge_of) {
            dl.add_polyline(edge, GLOW, DrawFlags::CLOSED, 2.5);
        }
        if let Some(Drop::Slot(path, i)) = &drop {
            let same = |z: &Zone| matches!(z, Zone::Slot(p, n, _) if p == path && n == i);
            if let Some((r, Zone::Slot(.., slot))) = scene.zones.iter().find(|(_, z)| same(z)) {
                let edge = layout::slot_edge(*slot, r.expand(2.0));
                dl.add_polyline(&edge, GLOW, DrawFlags::CLOSED, 3.0);
            }
        }
        scale(dl, first, board.min, zoom);
        if shown.is_empty() && !matches!(self.gesture, Gesture::Drag { .. }) {
            let lines = [
                (LABEL, "Drag a block here to start"),
                (MUTED, "Scripts begin with a yellow Events block."),
            ];
            let mut at = board.center() - Vec2::new(0.0, 24.0);
            for (color, text) in lines {
                let size = fonts.calc_text_size(text);
                let left = Vec2::new(at.x - size.x * 0.5, at.y);
                dl.add_text_with_atlas(fonts, left, color, text);
                at.y += size.y + 8.0;
            }
        }
        dl.pop_clip_rect();

        let searching = !self.search.trim().is_empty();
        let on_shelf = palette.contains(mouse) && mouse.y > area.min.y + SHELF_TOP - 8.0;
        let pointed = items.iter().find(|(r, _)| on_shelf && r.contains(mouse));
        dl.push_clip_rect(palette.min, palette.max, true);
        dl.add_rect_filled(palette.min, palette.max, PANEL);
        let first = dl.vtx_buffer.len();
        goods.paint(dl);
        scale(dl, first, corner, SHELF);
        if items.is_empty() {
            let at = corner + Vec2::new(SHELF_X, SHELF_TOP);
            dl.add_text_with_atlas(fonts, at, MUTED, "No block matches.");
        }
        // The title stays while the blocks scroll below it.
        let title = Rect::from_pos_size(corner, Vec2::new(PALETTE, SHELF_TOP - 8.0));
        dl.add_rect_filled(title.min, title.max, PANEL);
        let category = Category::ALL[self.category];
        let text = if searching {
            "Found blocks"
        } else {
            category.label()
        };
        let at = Vec2::new(
            corner.x + SHELF_X,
            title.center().y - fonts.calc_text_size(text).y * 0.5,
        );
        dl.add_text_with_atlas(fonts, at, LABEL, text);
        dl.pop_clip_rect();
        if let Some((r, op)) = pointed
            && matches!(self.gesture, Gesture::None)
            && r.max.x > palette.max.x - 4.0
        {
            // A wide block shows its end while the pointer is on it.
            let mut whole = Scene::new(fonts);
            whole.stack(
                &[Block::new(*op)],
                corner + (r.min - corner) * (1.0 / SHELF),
                None,
            );
            let clip = Vec2::new(corner.x, area.min.y + SHELF_TOP - 8.0);
            dl.push_clip_rect(clip, area.max, true);
            let first = dl.vtx_buffer.len();
            whole.paint(dl);
            scale(dl, first, corner, SHELF);
            dl.pop_clip_rect();
        }

        // Categories: a round icon over its name, or beside it where there is little height.
        let column = Rect::new(area.min, Vec2::new(list_x, area.max.y));
        dl.push_clip_rect(column.min, column.max, true);
        dl.add_rect_filled(column.min, column.max, RAIL);
        let row = ((area.size().y - 8.0) / Category::ALL.len() as f32).min(62.0);
        let tab = |i: usize| {
            let at = area.min + Vec2::new(0.0, 4.0 + i as f32 * row);
            Rect::from_pos_size(at, Vec2::new(CATEGORIES, row))
        };
        for (i, c) in Category::ALL.into_iter().enumerate() {
            let r = tab(i);
            let active = i == self.category && !searching;
            let over = r.contains(mouse) && matches!(self.gesture, Gesture::None);
            let color = skin::color(c.rgb(), if over && !active { 1.12 } else { 1.0 });
            if active {
                dl.add_rect_filled(r.min, r.max, PANEL);
                dl.add_rect_filled(r.min, Vec2::new(r.min.x + 3.0, r.max.y), color);
            }
            let ink = if active || over { LABEL } else { MUTED };
            let size = fonts.calc_text_size(c.label());
            let tall = row >= 46.0;
            let (dot, text) = if tall {
                let dot = Vec2::new(r.center().x, r.min.y + row * 0.5 - 9.0);
                (dot, Vec2::new(r.center().x - size.x * 0.44, dot.y + 15.0))
            } else {
                let mid = r.center().y;
                (
                    Vec2::new(r.min.x + 14.0, mid),
                    Vec2::new(r.min.x + 24.0, mid - size.y * 0.42),
                )
            };
            let radius = if tall { 13.0 } else { 6.0 };
            dl.add_circle_filled_ex(dot, radius, color, 32);
            if tall {
                skin::icon(dl, c, dot);
            }
            // Slightly smaller than the rest of the editor, so long names fit.
            let first = dl.vtx_buffer.len();
            dl.add_text_with_atlas(fonts, text, ink, c.label());
            scale(dl, first, text, if tall { 0.88 } else { 0.8 });
        }
        dl.pop_clip_rect();
        let edge = Vec2::new(palette.max.x, area.min.y);
        dl.add_line(edge, palette.max, LINE, 1.0);
        if let Gesture::Drag { held, grab, .. } = &self.gesture {
            let mut hand = Scene::new(fonts);
            hand.stack(held, point - *grab, None);
            dl.push_clip_rect(area.min, area.max, true);
            let first = dl.vtx_buffer.len();
            hand.paint(dl);
            scale(dl, first, board.min, zoom);
            dl.pop_clip_rect();
        }
        let hit = scene.hit(point).filter(|_| board.contains(mouse)).cloned();
        let zones = std::mem::take(&mut scene.zones);
        let shelf_hit = pointed.copied();

        // The text field is submitted before the canvas button, so it gets the clicks.
        let was_busy = self.busy;
        let mut changed = self.text_field(ctx, stacks, &zones, board.min);
        ctx.set_cursor_screen_pos(area.min);
        invisible_button(
            ctx,
            "##block_canvas",
            area.size(),
            ButtonFlags::MOUSE_BUTTON_MASK,
        );
        let hovered = ctx.is_item_hovered(HoveredFlags::NONE);
        changed |= self.popups(ctx, stacks, names);
        self.busy = self.edit.is_some() || self.menu.is_some() || self.pick.is_some();
        if hovered
            && matches!(self.gesture, Gesture::None)
            && palette.contains(mouse)
            && let Some((_, op)) = shelf_hit
            && let Some(help) = op.help()
        {
            rimgui::set_tooltip(ctx, help);
        }
        if !self.busy && matches!(self.gesture, Gesture::None) {
            let paste_at = if hovered && board.contains(mouse) {
                point - origin
            } else {
                Vec2::new(24.0, 24.0) - self.pan
            };
            changed |= self.shortcuts(ctx, stacks, paste_at);
        }
        let io = &ctx.io;
        if !io.app_focused || io.is_key_pressed(Key::Escape, false) {
            // The scene still holds the original program.
            self.gesture = Gesture::None;
            self.selected = None;
            return changed;
        }
        let pressed = |b: MouseButton| hovered && !was_busy && io.mouse_clicked[b as usize];
        let released = |b: MouseButton| io.mouse_released[b as usize];
        let down = |b: MouseButton| io.mouse_down[b as usize];
        match std::mem::take(&mut self.gesture) {
            Gesture::None => {
                let wheel = io.mouse_wheel;
                if hovered && palette.contains(mouse) {
                    self.scroll = (self.scroll - wheel * 48.0).clamp(0.0, overflow);
                } else if hovered && !self.busy && wheel != 0.0 {
                    if io.key_ctrl {
                        self.zoom = (zoom * 1.12_f32.powf(wheel)).clamp(MIN_ZOOM, MAX_ZOOM);
                        // The point under the cursor stays in place.
                        self.pan += (mouse - board.min) * (1.0 / self.zoom - 1.0 / zoom);
                    } else if io.key_shift {
                        self.pan.x += wheel * 48.0 / zoom;
                    } else {
                        self.pan.y += wheel * 48.0 / zoom;
                    }
                }
                if pressed(MouseButton::Left) && palette.contains(mouse) {
                    if let Some(i) = (0..Category::ALL.len()).find(|&i| tab(i).contains(mouse)) {
                        self.category = i;
                        self.scroll = 0.0;
                        self.search.clear();
                    } else if let Some((r, op)) = shelf_hit {
                        self.gesture = Gesture::Drag {
                            rest: stacks.clone(),
                            held: vec![Block::new(op)],
                            grab: (mouse - r.min) * (1.0 / SHELF),
                            clicked: Some(mouse),
                        };
                    }
                } else if pressed(MouseButton::Left) {
                    self.gesture = match hit {
                        Some((r, zone)) => {
                            let (Zone::Block(path) | Zone::Slot(path, ..)) = &zone;
                            self.selected = Some(path.clone());
                            Gesture::Press {
                                grab: point - outline(&zones, path).map_or(r.min, |r| r.min),
                                zone,
                                start: mouse,
                            }
                        }
                        None => {
                            self.selected = None;
                            Gesture::Pan(MouseButton::Left)
                        }
                    };
                } else if pressed(MouseButton::Middle) {
                    self.gesture = Gesture::Pan(MouseButton::Middle);
                } else if pressed(MouseButton::Right)
                    && let Some((_, Zone::Block(path) | Zone::Slot(path, ..))) = hit
                {
                    self.selected = Some(path.clone());
                    self.menu = Some(path);
                    ctx.open_popup(MENU);
                }
            }
            Gesture::Pan(b) => {
                if down(b) {
                    self.pan += io.mouse_delta * (1.0 / zoom);
                    self.gesture = Gesture::Pan(b);
                }
            }
            Gesture::Press { zone, start, grab } => {
                if released(MouseButton::Left) {
                    if let Zone::Slot(path, i, slot) = zone {
                        self.open_slot(ctx, stacks, path, i, slot);
                    }
                } else if (mouse - start).length_sqr() > CLICK * CLICK {
                    let (Zone::Block(path) | Zone::Slot(path, ..)) = zone;
                    let mut rest = stacks.clone();
                    let held = program::take(&mut rest, &path, io.key_ctrl);
                    self.selected = None;
                    if !held.is_empty() {
                        self.gesture = Gesture::Drag {
                            rest,
                            held,
                            grab,
                            clicked: None,
                        };
                    }
                } else {
                    self.gesture = Gesture::Press { zone, start, grab };
                }
            }
            Gesture::Drag {
                rest,
                mut held,
                grab,
                clicked,
            } => {
                let still = |start: Vec2| (mouse - start).length_sqr() <= CLICK * CLICK;
                if down(MouseButton::Left) && !released(MouseButton::Left) {
                    self.gesture = Gesture::Drag {
                        rest,
                        held,
                        grab,
                        clicked: clicked.filter(|&start| still(start)),
                    };
                } else {
                    *stacks = rest;
                    changed = true;
                    if clicked.is_some_and(still) {
                        let free = [0.0, bottom(ctx, stacks)];
                        let after = self.selected.take();
                        let block = held.remove(0);
                        self.selected = Some(program::append(stacks, after, block, free));
                    } else if !palette.contains(mouse) {
                        self.selected = release(stacks, held, drop, point - grab - origin);
                    }
                }
            }
        }
        changed
    }

    fn shortcuts(&mut self, ctx: &Context, stacks: &mut Vec<Stack>, at: Vec2) -> bool {
        let io = &ctx.io;
        if io.want_text_input || !ctx.is_window_focused(FocusedFlags::ROOT_AND_CHILD_WINDOWS) {
            return false;
        }
        let ctrl = |key| io.key_ctrl && !io.key_alt && io.is_key_pressed(key, false);
        let selected = self
            .selected
            .clone()
            .filter(|path| program::block_mut(stacks, path).is_some());
        if ctrl(Key::V) && !self.clipboard.is_empty() {
            stacks.push(Stack {
                at: [at.x, at.y],
                blocks: self.clipboard.clone(),
            });
            self.selected = Some(Path::root(stacks.len() - 1, 0));
            return true;
        }
        let Some(path) = selected else { return false };
        if io.is_key_pressed(Key::Delete, false) || io.is_key_pressed(Key::Backspace, false) {
            program::take(stacks, &path, true);
            self.selected = None;
            return true;
        }
        if ctrl(Key::X) {
            self.clipboard = program::take(stacks, &path, false);
            self.selected = None;
            return true;
        }
        if ctrl(Key::C) {
            self.clipboard = program::take(&mut stacks.clone(), &path, false);
        }
        if ctrl(Key::D) {
            self.selected = program::duplicate(stacks, &path);
            return true;
        }
        false
    }

    /// Best place for the blocks in hand.
    fn drop_at(
        &self,
        ctx: &Context,
        origin: Vec2,
        over_palette: bool,
        mouse: Vec2,
    ) -> Option<Drop> {
        let Gesture::Drag {
            rest, held, grab, ..
        } = &self.gesture
        else {
            return None;
        };
        if over_palette {
            return None;
        }
        let mut stacks = rest.clone();
        let mut scene = Scene::new(&ctx.fonts);
        for (i, stack) in rest.iter().enumerate() {
            scene.stack(&stack.blocks, origin + Vec2::from(stack.at), Some(i));
        }
        let at = mouse - *grab;
        let first = held.first()?;
        if first.op.spec().shape.is_value() {
            let hand = Rect::from_pos_size(at, scene.size(first));
            // The topmost slot under the pointer or the left end of the block.
            return scene.zones.iter().rev().find_map(|(r, zone)| {
                let Zone::Slot(path, i, _) = zone else {
                    return None;
                };
                let left = Vec2::new(hand.min.x + 8.0, hand.center().y);
                let near = r.expand(4.0);
                ((near.contains(mouse) || near.contains(left))
                    && program::fits_slot(&mut stacks, path, *i, first))
                .then(|| Drop::Slot(path.clone(), *i))
            });
        }
        scene
            .gaps
            .iter()
            .map(|gap| ((gap.at - at).length_sqr(), gap))
            .filter(|(d, _)| *d < SNAP * SNAP)
            .filter(|(_, gap)| program::fits(&mut stacks, &gap.path, held))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, gap)| Drop::Gap(gap.path.clone()))
    }

    fn open_slot(
        &mut self,
        ctx: &mut Context,
        stacks: &mut [Stack],
        path: Path,
        slot: usize,
        kind: Slot,
    ) {
        let arg = program::block_mut(stacks, &path).and_then(|b| b.args.get(slot).cloned());
        let text = match arg {
            Some(Arg::Num(v)) => v.to_string(),
            Some(Arg::Text(t)) => t,
            _ => return,
        };
        if layout::dropdown(kind) {
            self.custom.clear();
            self.pick = Some((path, slot, kind));
            ctx.open_popup(PICK);
        } else {
            self.edit = Some(Edit {
                path,
                slot,
                text,
                focus: true,
            });
        }
    }

    /// Types right inside the slot. Enter, Tab or a click elsewhere keeps the value.
    fn text_field(
        &mut self,
        ctx: &mut Context,
        stacks: &mut [Stack],
        zones: &[(Rect, Zone)],
        corner: Vec2,
    ) -> bool {
        let Some(mut edit) = self.edit.take() else {
            return false;
        };
        let zone = zones.iter().find_map(|(r, z)| match z {
            Zone::Slot(p, i, slot) if *p == edit.path && *i == edit.slot => Some((*r, *slot)),
            _ => None,
        });
        let Some((rect, slot)) = zone else {
            return false;
        };
        let number = matches!(slot, Slot::Num(_));
        let at = corner + (rect.min - corner) * self.zoom;
        ctx.set_cursor_screen_pos(at - Vec2::new(2.0, 2.0));
        ctx.set_next_item_width((rect.size().x * self.zoom + 24.0).max(84.0));
        if edit.focus {
            // What a click into the field would do, with everything selected.
            let id = ctx.get_id_str("##block_text");
            ctx.set_active_id(id, ctx.current_window_idx);
            ctx.active_id_source = rimgui::ActiveIdSource::Keyboard;
            ctx.input_text_id = id;
            ctx.input_text_select_start = 0;
            ctx.input_text_cursor = edit.text.len();
        }
        let flags = if number {
            InputTextFlags::CHARS_DECIMAL | InputTextFlags::AUTO_SELECT_ALL
        } else {
            InputTextFlags::AUTO_SELECT_ALL
        };
        input_text_ex(ctx, "##block_text", &mut edit.text, 200, flags);
        let done = ctx.is_item_deactivated()
            || ctx.io.is_key_pressed(Key::Enter, false)
            || (!edit.focus && !ctx.is_item_active());
        let cancel = ctx.io.is_key_pressed(Key::Escape, false);
        if !done && !cancel {
            edit.focus = false;
            self.edit = Some(edit);
            return false;
        }
        let value = match (number, edit.text.trim().parse::<f64>()) {
            (true, Ok(v)) if v.is_finite() => Arg::Num(v),
            (true, _) => return false,
            (false, _) => Arg::Text(edit.text),
        };
        if cancel {
            return false;
        }
        program::plug(stacks, &edit.path, edit.slot, value);
        true
    }

    fn popups(&mut self, ctx: &mut Context, stacks: &mut Vec<Stack>, names: &[String]) -> bool {
        let mut changed = false;
        if let Some(path) = self.menu.clone() {
            if ctx.begin_popup(MENU) {
                let command = !matches!(path.steps.last(), Some(Step::Arg(_)));
                if menu_item(ctx, "Duplicate   Ctrl+D", false) {
                    self.selected = program::duplicate(stacks, &path);
                    changed = true;
                }
                if menu_item(ctx, "Copy   Ctrl+C", false) {
                    self.clipboard = program::take(&mut stacks.clone(), &path, false);
                }
                if menu_item(ctx, "Cut   Ctrl+X", false) {
                    self.clipboard = program::take(stacks, &path, false);
                    changed = true;
                }
                if menu_item(ctx, "Delete block   Del", false) {
                    program::take(stacks, &path, true);
                    changed = true;
                }
                if command && menu_item(ctx, "Delete with blocks below", false) {
                    program::take(stacks, &path, false);
                    changed = true;
                }
                ctx.end_popup();
            } else {
                self.menu = None;
            }
        }
        if let Some((path, slot, kind)) = self.pick.clone() {
            if ctx.begin_popup(PICK) {
                if let Some(value) = self.choices(ctx, kind, stacks, names) {
                    program::plug(stacks, &path, slot, Arg::Text(value));
                    changed = true;
                    ctx.close_current_popup();
                }
                ctx.end_popup();
            } else {
                self.pick = None;
            }
        }
        changed
    }
    fn choices(
        &mut self,
        ctx: &mut Context,
        kind: Slot,
        stacks: &[Stack],
        names: &[String],
    ) -> Option<String> {
        let (options, free): (Vec<String>, _) = match kind {
            Slot::Choice(all) => (all.iter().map(|s| s.to_string()).collect(), None),
            Slot::Key(_) => (KEYS.iter().map(|s| s.to_string()).collect(), None),
            Slot::Target(_) => {
                let special = TARGETS.iter().map(|s| s.to_string());
                (
                    special.chain(names.iter().cloned()).collect(),
                    Some("Name or tag"),
                )
            }
            Slot::Variable => (program::variables(stacks), Some("New variable")),
            _ => return None,
        };
        let mut chosen = None;
        if let Some(hint) = free {
            ctx.set_next_item_width(150.0);
            rimgui::input_text_hint(ctx, "##block_custom", hint, &mut self.custom, 64);
            ctx.same_line();
            if button(ctx, "Use") && !self.custom.trim().is_empty() {
                chosen = Some(self.custom.trim().to_owned());
            }
        }
        let height = (options.len() as f32 * 24.0 + 8.0).min(260.0);
        ctx.begin_child("##block_options", Vec2::new(220.0, height));
        for (i, option) in options.iter().enumerate() {
            if selectable(ctx, &format!("{option}##option_{i}"), false) {
                chosen = Some(option.clone());
            }
        }
        ctx.end_child();
        chosen
    }
}

/// Area of a block with everything it wraps.
fn outline(zones: &[(Rect, Zone)], path: &Path) -> Option<Rect> {
    zones
        .iter()
        .filter(|(_, z)| matches!(z, Zone::Block(p) if p == path))
        .map(|(r, _)| *r)
        .reduce(|a, b| Rect::new(a.min.min(b.min), a.max.max(b.max)))
}
/// Scales what was drawn since vertex `first`. Clip rectangles stay as they are.
fn scale(dl: &mut DrawList, first: usize, center: Vec2, zoom: f32) {
    if zoom != 1.0 {
        for v in &mut dl.vtx_buffer[first..] {
            v.pos[0] = center.x + (v.pos[0] - center.x) * zoom;
            v.pos[1] = center.y + (v.pos[1] - center.y) * zoom;
        }
    }
}
/// Free height below all stacks.
fn bottom(ctx: &Context, stacks: &[Stack]) -> f32 {
    let scene = Scene::new(&ctx.fonts);
    let end = |s: &Stack| s.at[1] + s.blocks.iter().map(|b| scene.size(b).y).sum::<f32>() + 24.0;
    stacks.iter().map(end).fold(0.0, f32::max)
}
/// Lines stacks up in columns, in their current reading order.
fn tidy(ctx: &Context, stacks: &mut [Stack]) -> bool {
    const COLUMN: f32 = 700.0;
    let scene = Scene::new(&ctx.fonts);
    let mut order: Vec<usize> = (0..stacks.len()).collect();
    order.sort_by(|&a, &b| {
        let column = |i: usize| (stacks[i].at[0] / 240.0).round();
        (column(a).total_cmp(&column(b))).then(stacks[a].at[1].total_cmp(&stacks[b].at[1]))
    });
    let (mut x, mut y, mut width) = (0.0, 0.0, 0.0_f32);
    let mut moved = false;
    for i in order {
        let sizes = stacks[i].blocks.iter().map(|b| scene.size(b));
        let size = sizes.fold(Vec2::ZERO, |a, b| Vec2::new(a.x.max(b.x), a.y + b.y));
        if y > 0.0 && y + size.y > COLUMN {
            (x, y, width) = (x + width + 40.0, 0.0, 0.0);
        }
        moved |= stacks[i].at != [x, y];
        stacks[i].at = [x, y];
        y += size.y + 28.0;
        width = width.max(size.x);
    }
    moved
}

/// Puts the blocks in hand down and returns where they are now.
fn release(
    stacks: &mut Vec<Stack>,
    mut held: Vec<Block>,
    drop: Option<Drop>,
    at: Vec2,
) -> Option<Path> {
    match drop {
        Some(Drop::Gap(path)) => {
            program::insert(stacks, &path, held);
            Some(path)
        }
        Some(Drop::Slot(path, i)) => {
            let value = held.remove(0);
            if let Some(old) = program::plug(stacks, &path, i, value.into()) {
                stacks.push(Stack {
                    at: [at.x + 60.0, at.y + 40.0],
                    blocks: vec![old],
                });
            }
            Some(path.then(Step::Arg(i)))
        }
        None => {
            stacks.push(Stack {
                at: [at.x, at.y],
                blocks: held,
            });
            Some(Path::root(stacks.len() - 1, 0))
        }
    }
}

/// Scripts that can start, for the inspector.
pub fn runnable(blocks: &BlocksComponent) -> usize {
    let hat = |s: &&Stack| {
        s.blocks
            .first()
            .is_some_and(|b| b.op.spec().shape == Shape::Hat)
    };
    blocks.stacks.iter().filter(hat).count()
}

#[cfg(test)]
mod tests;
