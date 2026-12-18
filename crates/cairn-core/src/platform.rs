//! Cross-platform runtime detection, capability flags, and Wayland pointer-lock state machine.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Target platform family supported by Cairn Engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlatformKind {
    Windows,
    Linux,
    Android,
    Web,
}

impl PlatformKind {
    /// Detects the active target platform at compile time.
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_arch = "wasm32") {
            Self::Web
        } else {
            Self::Linux
        }
    }

    /// Returns a stable lowercase identifier for this platform.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Android => "android",
            Self::Web => "web",
        }
    }

    /// Returns the baseline runtime capabilities for this platform.
    pub const fn capabilities(self) -> PlatformCapabilities {
        PlatformCapabilities::for_platform(self)
    }
}

impl fmt::Display for PlatformKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Runtime feature capability flags derived from the platform and session environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformCapabilities {
    pub supports_pointer_lock: bool,
    pub supports_pointer_confinement: bool,
    pub supports_native_filesystem: bool,
    pub supports_threading: bool,
    pub supports_dynamic_libraries: bool,
    pub supports_wayland: bool,
    pub prefers_touch_input: bool,
    pub supports_compute_shaders: bool,
}

impl PlatformCapabilities {
    /// Returns baseline capabilities for a given [`PlatformKind`].
    pub const fn for_platform(kind: PlatformKind) -> Self {
        match kind {
            PlatformKind::Windows => Self {
                supports_pointer_lock: true,
                supports_pointer_confinement: true,
                supports_native_filesystem: true,
                supports_threading: true,
                supports_dynamic_libraries: true,
                supports_wayland: false,
                prefers_touch_input: false,
                supports_compute_shaders: true,
            },
            PlatformKind::Linux => Self {
                supports_pointer_lock: true,
                supports_pointer_confinement: true,
                supports_native_filesystem: true,
                supports_threading: true,
                supports_dynamic_libraries: true,
                supports_wayland: true,
                prefers_touch_input: false,
                supports_compute_shaders: true,
            },
            PlatformKind::Android => Self {
                supports_pointer_lock: false,
                supports_pointer_confinement: false,
                supports_native_filesystem: true,
                supports_threading: true,
                supports_dynamic_libraries: true,
                supports_wayland: false,
                prefers_touch_input: true,
                supports_compute_shaders: true,
            },
            PlatformKind::Web => Self {
                supports_pointer_lock: true,
                supports_pointer_confinement: false,
                supports_native_filesystem: false,
                supports_threading: false,
                supports_dynamic_libraries: false,
                supports_wayland: false,
                prefers_touch_input: false,
                supports_compute_shaders: false,
            },
        }
    }

    /// Computes capabilities for the current platform, inspecting Linux Wayland environment hints.
    pub fn current() -> Self {
        let kind = PlatformKind::current();
        if kind == PlatformKind::Linux {
            let wayland_session = std::env::var_os("WAYLAND_DISPLAY").is_some()
                || std::env::var("XDG_SESSION_TYPE")
                    .map(|v| v.eq_ignore_ascii_case("wayland"))
                    .unwrap_or(false);
            Self::from_env(kind, wayland_session, true)
        } else {
            Self::for_platform(kind)
        }
    }

    /// Computes capabilities from explicit runtime session flags (useful for testing and headless hosts).
    pub const fn from_env(
        kind: PlatformKind,
        wayland_session: bool,
        pointer_constraints_available: bool,
    ) -> Self {
        let mut caps = Self::for_platform(kind);
        if matches!(kind, PlatformKind::Linux) {
            caps.supports_wayland = wayland_session;
            if wayland_session {
                caps.supports_pointer_lock = pointer_constraints_available;
                caps.supports_pointer_confinement = pointer_constraints_available;
            }
        }
        caps
    }
}

impl Default for PlatformCapabilities {
    fn default() -> Self {
        Self::current()
    }
}

/// Pointer capture state for Wayland and cross-platform viewport input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PointerLockState {
    #[default]
    Unlocked,
    Locked,
    Confined,
}

/// Events driving [`WaylandPointerLock`] transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PointerLockEvent {
    Toggle,
    Escape,
    RequestLock,
    RequestConfine,
    Unlock,
    FocusLost,
    CompositorRevoked,
}

/// State machine coordinating pointer lock/confinement behavior with Escape and fallback handling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaylandPointerLock {
    state: PointerLockState,
    preferred_mode: PointerLockState,
    supports_lock: bool,
    supports_confine: bool,
    transition_count: u64,
}

impl Default for WaylandPointerLock {
    fn default() -> Self {
        Self::new()
    }
}

impl WaylandPointerLock {
    /// Creates a new unlocked pointer-lock state machine preferring [`PointerLockState::Locked`].
    pub const fn new() -> Self {
        Self {
            state: PointerLockState::Unlocked,
            preferred_mode: PointerLockState::Locked,
            supports_lock: true,
            supports_confine: true,
            transition_count: 0,
        }
    }

    /// Creates a pointer-lock state machine configured from [`PlatformCapabilities`].
    pub const fn with_capabilities(caps: PlatformCapabilities) -> Self {
        let preferred_mode = if caps.supports_pointer_lock {
            PointerLockState::Locked
        } else if caps.supports_pointer_confinement {
            PointerLockState::Confined
        } else {
            PointerLockState::Unlocked
        };
        Self {
            state: PointerLockState::Unlocked,
            preferred_mode,
            supports_lock: caps.supports_pointer_lock,
            supports_confine: caps.supports_pointer_confinement,
            transition_count: 0,
        }
    }

    /// Sets the mode entered when [`Self::toggle`] is called from [`PointerLockState::Unlocked`].
    pub fn set_preferred_mode(&mut self, mode: PointerLockState) {
        self.preferred_mode = match mode {
            PointerLockState::Unlocked => PointerLockState::Locked,
            other => other,
        };
    }

    /// Returns the preferred capture mode used by [`Self::toggle`].
    pub const fn preferred_mode(&self) -> PointerLockState {
        self.preferred_mode
    }

    /// Returns the current pointer state.
    pub const fn state(&self) -> PointerLockState {
        self.state
    }

    /// Returns the total number of state transitions performed.
    pub const fn transition_count(&self) -> u64 {
        self.transition_count
    }

    pub const fn is_unlocked(&self) -> bool {
        matches!(self.state, PointerLockState::Unlocked)
    }

    pub const fn is_locked(&self) -> bool {
        matches!(self.state, PointerLockState::Locked)
    }

    pub const fn is_confined(&self) -> bool {
        matches!(self.state, PointerLockState::Confined)
    }

    /// Returns `true` when the pointer is either locked or confined.
    pub const fn is_captured(&self) -> bool {
        !self.is_unlocked()
    }

    /// Returns `true` when the OS cursor should remain visible.
    pub const fn cursor_visible(&self) -> bool {
        !matches!(self.state, PointerLockState::Locked)
    }

    /// Returns `true` when relative pointer deltas should drive camera look.
    pub const fn relative_motion_active(&self) -> bool {
        matches!(self.state, PointerLockState::Locked)
    }

    /// Updates compositor capability flags; releases capture if the active mode is no longer valid.
    pub fn update_capabilities(&mut self, supports_lock: bool, supports_confine: bool) {
        self.supports_lock = supports_lock;
        self.supports_confine = supports_confine;
        match self.state {
            PointerLockState::Locked if !supports_lock => {
                let next = if supports_confine {
                    PointerLockState::Confined
                } else {
                    PointerLockState::Unlocked
                };
                self.set_state(next);
            }
            PointerLockState::Confined if !supports_confine => {
                self.set_state(PointerLockState::Unlocked);
            }
            _ => {}
        }
    }

    /// Applies an event and returns the resulting [`PointerLockState`].
    pub fn apply(&mut self, event: PointerLockEvent) -> PointerLockState {
        match event {
            PointerLockEvent::Toggle => self.toggle(),
            PointerLockEvent::Escape => {
                self.on_escape();
                self.state
            }
            PointerLockEvent::RequestLock => self.lock(),
            PointerLockEvent::RequestConfine => self.confine(),
            PointerLockEvent::Unlock
            | PointerLockEvent::FocusLost
            | PointerLockEvent::CompositorRevoked => self.unlock(),
        }
    }

    /// Toggles between [`PointerLockState::Unlocked`] and the preferred capture mode.
    pub fn toggle(&mut self) -> PointerLockState {
        if self.is_captured() {
            self.unlock()
        } else {
            let target = self.resolve_mode(self.preferred_mode);
            self.set_state(target);
            self.state
        }
    }

    /// Handles the Escape key. Returns `true` if Escape released an active lock or confinement.
    pub fn on_escape(&mut self) -> bool {
        if self.is_captured() {
            self.set_state(PointerLockState::Unlocked);
            true
        } else {
            false
        }
    }

    /// Explicitly requests [`PointerLockState::Locked`], falling back to confined or unlocked if unsupported.
    pub fn lock(&mut self) -> PointerLockState {
        let target = self.resolve_mode(PointerLockState::Locked);
        self.set_state(target);
        self.state
    }

    /// Explicitly requests [`PointerLockState::Confined`], staying unlocked if unsupported.
    pub fn confine(&mut self) -> PointerLockState {
        let target = self.resolve_mode(PointerLockState::Confined);
        self.set_state(target);
        self.state
    }

    /// Releases any active pointer lock or confinement.
    pub fn unlock(&mut self) -> PointerLockState {
        self.set_state(PointerLockState::Unlocked);
        self.state
    }

    /// Releases capture when the window loses focus.
    pub fn on_focus_lost(&mut self) -> PointerLockState {
        self.unlock()
    }

    /// Releases capture when the Wayland compositor revokes the constraint.
    pub fn on_compositor_revoked(&mut self) -> PointerLockState {
        self.unlock()
    }

    fn resolve_mode(&self, requested: PointerLockState) -> PointerLockState {
        match requested {
            PointerLockState::Locked => {
                if self.supports_lock {
                    PointerLockState::Locked
                } else if self.supports_confine {
                    PointerLockState::Confined
                } else {
                    PointerLockState::Unlocked
                }
            }
            PointerLockState::Confined => {
                if self.supports_confine {
                    PointerLockState::Confined
                } else {
                    PointerLockState::Unlocked
                }
            }
            PointerLockState::Unlocked => PointerLockState::Unlocked,
        }
    }

    fn set_state(&mut self, next: PointerLockState) {
        if self.state != next {
            self.state = next;
            self.transition_count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_kind_display_and_as_str() {
        assert_eq!(PlatformKind::Windows.as_str(), "windows");
        assert_eq!(PlatformKind::Linux.as_str(), "linux");
        assert_eq!(PlatformKind::Android.as_str(), "android");
        assert_eq!(PlatformKind::Web.as_str(), "web");
        assert_eq!(PlatformKind::Linux.to_string(), "linux");

        let current = PlatformKind::current();
        assert!(!current.as_str().is_empty());
    }

    #[test]
    fn platform_capabilities_profiles_and_env() {
        let win = PlatformCapabilities::for_platform(PlatformKind::Windows);
        assert!(win.supports_pointer_lock);
        assert!(win.supports_pointer_confinement);
        assert!(!win.supports_wayland);

        let android = PlatformCapabilities::for_platform(PlatformKind::Android);
        assert!(android.prefers_touch_input);
        assert!(!android.supports_pointer_lock);

        let web = PlatformCapabilities::for_platform(PlatformKind::Web);
        assert!(web.supports_pointer_lock);
        assert!(!web.supports_native_filesystem);
        assert!(!web.supports_dynamic_libraries);

        let wayland_no_constraints =
            PlatformCapabilities::from_env(PlatformKind::Linux, true, false);
        assert!(wayland_no_constraints.supports_wayland);
        assert!(!wayland_no_constraints.supports_pointer_lock);
        assert!(!wayland_no_constraints.supports_pointer_confinement);

        let wayland_with_constraints =
            PlatformCapabilities::from_env(PlatformKind::Linux, true, true);
        assert!(wayland_with_constraints.supports_wayland);
        assert!(wayland_with_constraints.supports_pointer_lock);
        assert!(wayland_with_constraints.supports_pointer_confinement);

        let x11_linux = PlatformCapabilities::from_env(PlatformKind::Linux, false, false);
        assert!(!x11_linux.supports_wayland);
        assert!(x11_linux.supports_pointer_lock);
    }

    #[test]
    fn wayland_pointer_lock_toggle_and_escape() {
        let mut lock = WaylandPointerLock::new();
        assert_eq!(lock.state(), PointerLockState::Unlocked);
        assert!(lock.cursor_visible());
        assert!(!lock.relative_motion_active());
        assert!(!lock.on_escape());
        assert_eq!(lock.transition_count(), 0);

        assert_eq!(lock.toggle(), PointerLockState::Locked);
        assert!(lock.is_locked());
        assert!(lock.is_captured());
        assert!(!lock.cursor_visible());
        assert!(lock.relative_motion_active());
        assert_eq!(lock.transition_count(), 1);

        assert!(lock.on_escape());
        assert!(lock.is_unlocked());
        assert!(!lock.is_captured());
        assert_eq!(lock.transition_count(), 2);

        lock.set_preferred_mode(PointerLockState::Confined);
        assert_eq!(lock.toggle(), PointerLockState::Confined);
        assert!(lock.is_confined());
        assert!(lock.cursor_visible());
        assert!(!lock.relative_motion_active());
        assert_eq!(lock.toggle(), PointerLockState::Unlocked);
        assert_eq!(lock.transition_count(), 4);
    }

    #[test]
    fn wayland_pointer_lock_events_and_direct_transitions() {
        let mut lock = WaylandPointerLock::new();
        assert_eq!(
            lock.apply(PointerLockEvent::RequestConfine),
            PointerLockState::Confined
        );
        assert!(lock.on_escape());
        assert_eq!(lock.state(), PointerLockState::Unlocked);

        assert_eq!(
            lock.apply(PointerLockEvent::RequestLock),
            PointerLockState::Locked
        );
        assert_eq!(
            lock.apply(PointerLockEvent::RequestConfine),
            PointerLockState::Confined
        );
        assert_eq!(
            lock.apply(PointerLockEvent::FocusLost),
            PointerLockState::Unlocked
        );

        assert_eq!(lock.lock(), PointerLockState::Locked);
        assert_eq!(lock.on_compositor_revoked(), PointerLockState::Unlocked);
    }

    #[test]
    fn wayland_pointer_lock_capability_fallback() {
        let confine_only = PlatformCapabilities {
            supports_pointer_lock: false,
            supports_pointer_confinement: true,
            ..PlatformCapabilities::for_platform(PlatformKind::Linux)
        };
        let mut lock = WaylandPointerLock::with_capabilities(confine_only);
        assert_eq!(lock.lock(), PointerLockState::Confined);
        assert_eq!(lock.preferred_mode(), PointerLockState::Confined);

        lock.update_capabilities(false, false);
        assert_eq!(lock.state(), PointerLockState::Unlocked);
        assert_eq!(lock.toggle(), PointerLockState::Unlocked);
        assert_eq!(lock.confine(), PointerLockState::Unlocked);

        let mut downgraded = WaylandPointerLock::new();
        assert_eq!(downgraded.lock(), PointerLockState::Locked);
        downgraded.update_capabilities(false, true);
        assert_eq!(downgraded.state(), PointerLockState::Confined);
        downgraded.update_capabilities(false, false);
        assert_eq!(downgraded.state(), PointerLockState::Unlocked);
    }

    #[test]
    fn serde_roundtrip() {
        let caps = PlatformCapabilities::for_platform(PlatformKind::Linux);
        let mut lock = WaylandPointerLock::with_capabilities(caps);
        lock.lock();

        let json = serde_json::to_string(&lock).unwrap();
        let decoded: WaylandPointerLock = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, lock);

        let kind_json = serde_json::to_string(&PlatformKind::Android).unwrap();
        let kind_decoded: PlatformKind = serde_json::from_str(&kind_json).unwrap();
        assert_eq!(kind_decoded, PlatformKind::Android);
    }
}
