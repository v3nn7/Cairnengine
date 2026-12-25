//! Desktop-only, opt-in cursor capture policy with no window dependencies.
//! The application applies these decisions to its own Winit window.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CaptureAction {
    None,
    Acquire,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EscapeAction {
    Ignore,
    Release,
    Exit,
}

#[derive(Debug)]
pub(super) struct CursorCapture {
    enabled: bool,
    focused: bool,
    captured: bool,
    first_focus_pending: bool,
}

impl CursorCapture {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            focused: false,
            captured: false,
            first_focus_pending: enabled,
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn is_captured(&self) -> bool {
        self.captured
    }

    pub(super) fn focus_changed(&mut self, focused: bool) -> CaptureAction {
        self.focused = focused;
        if !self.enabled {
            return CaptureAction::None;
        }
        if !focused {
            if self.captured {
                self.release();
                return CaptureAction::Release;
            }
            return CaptureAction::None;
        }
        // Acquire once at startup. After Esc or Alt+Tab, only a deliberate
        // click should reacquire the pointer.
        if self.first_focus_pending {
            self.first_focus_pending = false;
            return CaptureAction::Acquire;
        }
        CaptureAction::None
    }

    pub(super) fn may_acquire(&self) -> bool {
        self.enabled && self.focused && !self.captured
    }

    pub(super) fn acquisition_finished(&mut self, succeeded: bool) {
        self.captured = succeeded && self.enabled && self.focused;
        self.first_focus_pending = false;
    }

    pub(super) fn release(&mut self) {
        self.captured = false;
        self.first_focus_pending = false;
    }

    pub(super) fn accept_motion(&self, legacy_right_down: bool) -> bool {
        if self.enabled {
            self.focused && self.captured
        } else {
            legacy_right_down
        }
    }

    pub(super) fn accept_keyboard(&self) -> bool {
        !self.enabled || (self.focused && self.captured)
    }

    pub(super) fn escape_action(&self, repeat: bool) -> EscapeAction {
        if self.enabled {
            if repeat {
                return EscapeAction::Ignore;
            }
            if self.captured {
                return EscapeAction::Release;
            }
        }
        EscapeAction::Exit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_camera_preserves_right_button_and_escape_behavior() {
        let mut c = CursorCapture::new(false);
        assert!(!c.enabled());
        assert_eq!(c.focus_changed(true), CaptureAction::None);
        assert!(!c.may_acquire());
        assert!(!c.is_captured());
        assert!(!c.accept_motion(false));
        assert!(c.accept_motion(true));
        assert!(c.accept_keyboard());
        assert_eq!(c.escape_action(false), EscapeAction::Exit);
    }

    #[test]
    fn focused_opt_in_uses_raw_motion_without_right_mouse_button() {
        let mut c = CursorCapture::new(true);
        assert!(c.enabled());
        assert!(!c.may_acquire());
        assert_eq!(c.focus_changed(false), CaptureAction::None);
        assert_eq!(c.focus_changed(true), CaptureAction::Acquire);
        assert!(c.may_acquire());
        assert!(!c.accept_keyboard());
        c.acquisition_finished(true);
        assert!(c.is_captured());
        assert!(c.accept_motion(false));
        assert!(c.accept_keyboard());
        assert!(!c.may_acquire());
        assert_eq!(c.focus_changed(true), CaptureAction::None);
    }

    #[test]
    fn focus_loss_releases_and_never_automatically_regrabs_after_alt_tab() {
        let mut c = CursorCapture::new(true);
        c.focus_changed(true);
        c.acquisition_finished(true);
        assert_eq!(c.focus_changed(false), CaptureAction::Release);
        assert!(!c.is_captured() && !c.accept_motion(true) && !c.accept_keyboard());
        assert!(!c.may_acquire());
        assert_eq!(c.focus_changed(true), CaptureAction::None);
        assert!(c.may_acquire()); // explicit click
        c.acquisition_finished(true);
        assert!(c.accept_motion(false));
    }

    #[test]
    fn escape_releases_and_held_escape_never_immediately_exits() {
        let mut c = CursorCapture::new(true);
        c.focus_changed(true);
        c.acquisition_finished(true);
        assert_eq!(c.escape_action(false), EscapeAction::Release);
        c.release();
        assert!(!c.is_captured() && !c.accept_motion(true));
        assert_eq!(c.escape_action(true), EscapeAction::Ignore);
        assert_eq!(c.focus_changed(true), CaptureAction::None);
        assert!(c.may_acquire());
        assert_eq!(c.escape_action(false), EscapeAction::Exit);
    }

    #[test]
    fn failed_grab_does_not_claim_capture_and_click_can_retry() {
        let mut c = CursorCapture::new(true);
        c.focus_changed(true);
        c.acquisition_finished(false);
        assert!(!c.is_captured() && !c.accept_motion(true));
        assert!(c.may_acquire());
        assert_eq!(c.focus_changed(false), CaptureAction::None);
        assert!(!c.may_acquire());
        assert_eq!(c.focus_changed(true), CaptureAction::None);
        c.acquisition_finished(true);
        assert!(c.accept_motion(false));
    }
}
