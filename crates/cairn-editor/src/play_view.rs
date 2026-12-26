//! Play that looks and handles like the standalone Player window: the same cursor capture
//! policy and, unless turned off, the game over the whole editor window.
use super::{CenterTab, EditorState, LogLevel, TEX_ID_VIEWPORT};
use cairn_play::cursor_capture::{CaptureAction, CursorCapture, EscapeAction};
use cairn_play::play_runtime::wants_cursor_capture;
use rimgui::{Cond, StyleVar, Vec2, WindowFlags, engine::image_widgets::image, im_col32};
use winit::{
    event::{ElementState, WindowEvent},
    window::CursorGrabMode,
};

const HINT_SECONDS: f32 = 4.0;

/// The editor panels come back while the game is paused.
pub(super) fn fullscreen(s: &EditorState) -> bool {
    s.is_playing
        && !s.is_paused
        && s.prefs_general.fullscreen_play
        && s.center_tab == CenterTab::Game
        && !s.prefs_open
        && !s.close_requested
}

pub(super) fn begin(s: &mut EditorState) {
    let player = s.play.as_ref().and_then(|p| p.player_id());
    // Automated screenshots must not take the user's cursor.
    let wanted = s.screenshot_path.is_none() && wants_cursor_capture(&s.scene, player);
    s.capture = CursorCapture::new(wanted);
    focus_changed(s, s.window.has_focus());
}
pub(super) fn end(s: &mut EditorState) {
    release(s);
    s.capture = CursorCapture::new(false);
}
pub(super) fn focus_changed(s: &mut EditorState, focused: bool) {
    match s.capture.focus_changed(focused) {
        CaptureAction::Acquire => acquire(s),
        CaptureAction::Release => free_cursor(s),
        CaptureAction::None => {}
    }
}
fn clear_input(s: &mut EditorState) {
    s.pressed_keys.clear();
    s.right_mouse_down = false;
    s.mouse_delta = Default::default();
}
fn free_cursor(s: &mut EditorState) {
    clear_input(s);
    let _ = s.window.set_cursor_grab(CursorGrabMode::None);
    s.window.set_cursor_visible(true);
}
pub(super) fn release(s: &mut EditorState) {
    let captured = s.capture.is_captured();
    s.capture.release();
    if captured {
        free_cursor(s);
    }
}
/// Called for a click on the game. Does nothing for cameras without cursor capture.
pub(super) fn acquire(s: &mut EditorState) {
    if !s.is_playing || s.is_paused || !s.capture.may_acquire() {
        return;
    }
    // Windows supports only Confined. Raw motion does not depend on the cursor position.
    let grab = if cfg!(target_os = "windows") {
        s.window.set_cursor_grab(CursorGrabMode::Confined)
    } else {
        s.window
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| s.window.set_cursor_grab(CursorGrabMode::Confined))
    };
    s.capture.acquisition_finished(grab.is_ok());
    match grab {
        Ok(()) => {
            clear_input(s);
            s.window.set_cursor_visible(false);
            // Panels must not react to the hidden pointer.
            s.im_ctx.add_mouse_pos_event(-f32::MAX, -f32::MAX);
        }
        Err(e) => s.log(
            LogLevel::Warn,
            format!("Cursor capture unavailable: {e}. Click the game to retry."),
        ),
    }
}
/// First Esc frees the cursor, the next one ends Play, like closing the Player.
pub(super) fn escape(s: &mut EditorState, repeat: bool) {
    match s.capture.escape_action(repeat) {
        EscapeAction::Release => release(s),
        EscapeAction::Exit => s.exit_play_mode(),
        EscapeAction::Ignore => {}
    }
}
/// Events that belong to the game while it owns the cursor. Releases still reach the panels,
/// so a button pressed before the capture does not stay down.
pub(super) fn game_only(s: &EditorState, event: &WindowEvent) -> bool {
    s.capture.is_captured()
        && match event {
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseWheel { .. } => true,
            WindowEvent::MouseInput { state, .. } => *state == ElementState::Pressed,
            WindowEvent::KeyboardInput { event, .. } => event.state == ElementState::Pressed,
            _ => false,
        }
}

pub(super) fn show(s: &mut EditorState) {
    let size = s.im_ctx.io.display_size;
    let scale = s.im_platform.scale_factor() as f32;
    s.viewport_size_px = [
        (size.x * scale).round().max(1.0) as u32,
        (size.y * scale).round().max(1.0) as u32,
    ];
    s.viewport_hovered = true;
    let ctx = &mut s.im_ctx;
    ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
    ctx.set_next_window_size(size, Cond::ALWAYS);
    ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::ZERO);
    let flags = WindowFlags::NO_TITLE_BAR
        | WindowFlags::NO_RESIZE
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SCROLLBAR;
    if ctx.begin_ex("##game_fullscreen", None, flags) {
        let at = ctx.get_cursor_screen_pos();
        image(ctx, TEX_ID_VIEWPORT, size);
        if s.play_elapsed < HINT_SECONDS {
            let hint = if s.capture.enabled() {
                "Esc: free the mouse, again: stop   |   F11: editor layout"
            } else {
                "Esc: stop   |   hold right mouse: look   |   F11: editor layout"
            };
            let text = ctx.calc_text_size(hint, false);
            let list = ctx.current_window().draw_list_idx;
            let at = at + Vec2::new((size.x - text.x) * 0.5, 14.0);
            let pad = Vec2::new(12.0, 6.0);
            let dl = &mut ctx.draw_lists[list];
            dl.add_rect_filled(at - pad, at + text + pad, im_col32(12, 15, 20, 190));
            dl.add_text_with_atlas(&ctx.fonts, at, im_col32(232, 237, 246, 255), hint);
        }
    }
    ctx.end();
    ctx.pop_style_var(1);
}
