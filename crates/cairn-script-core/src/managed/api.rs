//! Engine services callable from C# while a behaviour callback is running.
//!
//! The caller lends a [`ScriptWorld`] to one callback through [`enter`]. It is stored per
//! thread, so a script's background thread, or a call made after the callback returned, gets
//! `UNAVAILABLE` instead of touching the scene.
//! Layouts mirror `managed/Cairn.Managed.Host/World.cs`.
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub const FLAG_VISIBLE: u32 = 1;
pub const FLAG_HEALTH: u32 = 2;
pub const FLAG_ALIVE: u32 = 4;
pub const FLAG_RIGIDBODY: u32 = 8;
pub const FLAG_COLLIDER: u32 = 16;
pub const FLAG_TRIGGER: u32 = 32;

const NOT_FOUND: i32 = -1;
const UNAVAILABLE: i32 = -2;
const INVALID: i32 = -3;
const PANICKED: i32 = -4;
const MAX_TEXT: i32 = 4096;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EntityState {
    /// `0` for a root entity.
    pub parent: u64,
    pub flags: u32,
    pub health: f32,
    pub max_health: f32,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub world_position: [f32; 3],
    pub color: [f32; 3],
    pub opacity: f32,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayQuery {
    /// Entity skipped together with its children, or `0`.
    pub ignore: u64,
    pub origin: [f32; 3],
    pub direction: [f32; 3],
    pub max_distance: f32,
    pub include_triggers: u32,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RayHit {
    pub entity: u64,
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub distance: f32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextField {
    Name,
    Tag,
}
impl TextField {
    fn from_raw(raw: i32) -> Option<Self> {
        [Self::Name, Self::Tag]
            .get(usize::try_from(raw).ok()?)
            .copied()
    }
}
/// A validated write. Every number is finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EntityWrite {
    Position([f32; 3]),
    Rotation([f32; 3]),
    Scale([f32; 3]),
    Color([f32; 3]),
    Visible(bool),
    Health(f32),
    Damage(f32),
    /// `0..=1`
    Opacity(f32),
}
impl EntityWrite {
    fn from_raw(field: i32, v: [f32; 3]) -> Option<Self> {
        if v.iter().any(|x| !x.is_finite()) {
            return None;
        }
        Some(match field {
            0 => Self::Position(v),
            1 => Self::Rotation(v),
            2 => Self::Scale(v),
            3 => Self::Color(v),
            4 => Self::Visible(v[0] != 0.),
            5 if v[0] >= 0. => Self::Health(v[0]),
            6 if v[0] >= 0. => Self::Damage(v[0]),
            7 => Self::Opacity(v[0].clamp(0., 1.)),
            _ => return None,
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpawnKind<'a> {
    Empty(&'a str),
    Cube(&'a str),
    CopyOf(u64),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    NotFound,
    /// For example a health write on an entity without a health component.
    Invalid,
}
impl From<Denied> for i32 {
    fn from(d: Denied) -> i32 {
        match d {
            Denied::NotFound => NOT_FOUND,
            Denied::Invalid => INVALID,
        }
    }
}
/// The scene as scripts see it. Entity IDs are non-zero.
pub trait ScriptWorld {
    fn exists(&self, id: u64) -> bool;
    fn state(&self, id: u64) -> Option<EntityState>;
    fn text(&self, id: u64, field: TextField) -> Option<&str>;
    fn find(&self, field: TextField, value: &str) -> Vec<u64>;
    fn write(&mut self, id: u64, write: EntityWrite) -> Result<(), Denied>;
    fn spawn(&mut self, kind: SpawnKind<'_>, position: [f32; 3]) -> Result<u64, Denied>;
    fn destroy(&mut self, id: u64) -> Result<(), Denied>;
    fn raycast(&self, query: &RayQuery) -> Option<RayHit>;
}

type WorldPtr = *mut (dyn ScriptWorld + 'static);
thread_local! {
    static CURRENT: Cell<Option<WorldPtr>> = const { Cell::new(None) };
}
struct Restore(Option<WorldPtr>);
impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}
/// Lends `world` to C# for the duration of `call`.
pub(super) fn enter<T>(world: &mut dyn ScriptWorld, call: impl FnOnce() -> T) -> T {
    // SAFETY: only the lifetime is erased. `Restore` removes the pointer before the
    // borrow of `world` ends, also when unwinding.
    let ptr = unsafe { std::mem::transmute::<*mut (dyn ScriptWorld + '_), WorldPtr>(world) };
    let _restore = Restore(CURRENT.replace(Some(ptr)));
    call()
}
fn with(call: impl FnOnce(&mut dyn ScriptWorld) -> i32) -> i32 {
    // Taken out while in use, so a nested call can never alias the borrow.
    let Some(ptr) = CURRENT.take() else {
        return UNAVAILABLE;
    };
    let _restore = Restore(Some(ptr));
    // SAFETY: `enter` holds the unique borrow on this thread and waits for C# to return.
    // Unwinding must not cross into the CLR.
    catch_unwind(AssertUnwindSafe(|| call(unsafe { &mut *ptr }))).unwrap_or(PANICKED)
}
/// # Safety
/// `text` must be null or point to `len` readable bytes that outlive `'a`.
unsafe fn utf8<'a>(text: *const u8, len: i32) -> Option<&'a str> {
    if len == 0 {
        return Some("");
    }
    if text.is_null() || !(0..=MAX_TEXT).contains(&len) {
        return None;
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(text, len as usize) }).ok()
}

// SAFETY for all callbacks: pointers come from the engine-owned C# bridge, which passes stack
// or pinned memory of the declared size. Null is still rejected.
unsafe extern "C" fn get(id: u64, out: *mut EntityState) -> i32 {
    with(|w| {
        if out.is_null() {
            return INVALID;
        }
        let Some(state) = w.state(id) else {
            return NOT_FOUND;
        };
        unsafe { out.write(state) };
        0
    })
}
unsafe extern "C" fn set(id: u64, field: i32, value: *const [f32; 3]) -> i32 {
    with(|w| {
        if value.is_null() {
            return INVALID;
        }
        let Some(write) = EntityWrite::from_raw(field, unsafe { value.read() }) else {
            return INVALID;
        };
        w.write(id, write).map_or_else(i32::from, |()| 0)
    })
}
/// Returns the full length; copies only what fits.
unsafe extern "C" fn text(id: u64, field: i32, out: *mut u8, capacity: i32) -> i32 {
    with(|w| {
        let (Some(field), false, 0..) = (TextField::from_raw(field), out.is_null(), capacity)
        else {
            return INVALID;
        };
        let Some(value) = w.text(id, field) else {
            return NOT_FOUND;
        };
        let count = value.len().min(capacity as usize);
        unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), out, count) };
        i32::try_from(value.len()).unwrap_or(INVALID)
    })
}
/// Returns the number of matches; copies only what fits.
unsafe extern "C" fn find(
    field: i32,
    value: *const u8,
    len: i32,
    out: *mut u64,
    capacity: i32,
) -> i32 {
    with(|w| {
        let (Some(field), Some(value), false, 0..) = (
            TextField::from_raw(field),
            unsafe { utf8(value, len) },
            out.is_null(),
            capacity,
        ) else {
            return INVALID;
        };
        let ids = w.find(field, value);
        let count = ids.len().min(capacity as usize);
        unsafe { std::ptr::copy_nonoverlapping(ids.as_ptr(), out, count) };
        i32::try_from(ids.len()).unwrap_or(INVALID)
    })
}
unsafe extern "C" fn spawn(
    kind: i32,
    source: u64,
    name: *const u8,
    len: i32,
    position: *const [f32; 3],
    out: *mut u64,
) -> i32 {
    with(|w| {
        if position.is_null() || out.is_null() {
            return INVALID;
        }
        let position = unsafe { position.read() };
        let Some(name) = (unsafe { utf8(name, len) }) else {
            return INVALID;
        };
        let kind = match kind {
            0 => SpawnKind::Empty(name),
            1 => SpawnKind::Cube(name),
            2 => SpawnKind::CopyOf(source),
            _ => return INVALID,
        };
        if position.iter().any(|x| !x.is_finite()) {
            return INVALID;
        }
        match w.spawn(kind, position) {
            Ok(id) => {
                unsafe { out.write(id) };
                0
            }
            Err(e) => e.into(),
        }
    })
}
unsafe extern "C" fn destroy(id: u64) -> i32 {
    with(|w| w.destroy(id).map_or_else(i32::from, |()| 0))
}
/// Returns `1` for a hit and `0` for a miss.
unsafe extern "C" fn raycast(query: *const RayQuery, out: *mut RayHit) -> i32 {
    with(|w| {
        if query.is_null() || out.is_null() {
            return INVALID;
        }
        let query = unsafe { query.read() };
        // Infinity is a valid maximum distance.
        if query
            .origin
            .iter()
            .chain(&query.direction)
            .any(|x| !x.is_finite())
            || query.direction == [0.; 3]
            || query.max_distance.is_nan()
            || query.max_distance < 0.
        {
            return INVALID;
        }
        match w.raycast(&query) {
            Some(hit) => {
                unsafe { out.write(hit) };
                1
            }
            None => 0,
        }
    })
}

#[repr(C)]
pub(super) struct HostApi {
    version: u32,
    size: u32,
    get: unsafe extern "C" fn(u64, *mut EntityState) -> i32,
    set: unsafe extern "C" fn(u64, i32, *const [f32; 3]) -> i32,
    text: unsafe extern "C" fn(u64, i32, *mut u8, i32) -> i32,
    find: unsafe extern "C" fn(i32, *const u8, i32, *mut u64, i32) -> i32,
    spawn: unsafe extern "C" fn(i32, u64, *const u8, i32, *const [f32; 3], *mut u64) -> i32,
    destroy: unsafe extern "C" fn(u64) -> i32,
    raycast: unsafe extern "C" fn(*const RayQuery, *mut RayHit) -> i32,
}
pub(super) static HOST_API: HostApi = HostApi {
    version: super::ABI_VERSION,
    size: std::mem::size_of::<HostApi>() as u32,
    get,
    set,
    text,
    find,
    spawn,
    destroy,
    raycast,
};

#[cfg(test)]
mod tests {
    use super::*;
    /// One named entity (ID 7) that remembers its last write.
    #[derive(Default)]
    struct One(Option<EntityWrite>);
    impl ScriptWorld for One {
        fn exists(&self, id: u64) -> bool {
            id == 7
        }
        fn state(&self, id: u64) -> Option<EntityState> {
            self.exists(id).then(EntityState::default)
        }
        fn text(&self, id: u64, _: TextField) -> Option<&str> {
            self.exists(id).then_some("Gracz")
        }
        fn find(&self, _: TextField, value: &str) -> Vec<u64> {
            if value == "Gracz" {
                vec![7, 8, 9]
            } else {
                vec![]
            }
        }
        fn write(&mut self, id: u64, write: EntityWrite) -> Result<(), Denied> {
            self.exists(id).then_some(()).ok_or(Denied::NotFound)?;
            self.0 = Some(write);
            Ok(())
        }
        fn spawn(&mut self, _: SpawnKind<'_>, _: [f32; 3]) -> Result<u64, Denied> {
            panic!("must not unwind into C#")
        }
        fn destroy(&mut self, _: u64) -> Result<(), Denied> {
            Err(Denied::NotFound)
        }
        fn raycast(&self, _: &RayQuery) -> Option<RayHit> {
            None
        }
    }
    #[test]
    fn layouts_match_csharp() {
        assert_eq!(std::mem::size_of::<EntityState>(), 88);
        assert_eq!(std::mem::size_of::<RayQuery>(), 40);
        assert_eq!(std::mem::size_of::<RayHit>(), 40);
    }
    #[test]
    fn world_is_reachable_only_during_a_callback() {
        let mut state = EntityState::default();
        assert_eq!(unsafe { get(7, &mut state) }, UNAVAILABLE);
        let mut world = One::default();
        enter(&mut world, || {
            assert_eq!(unsafe { get(7, &mut state) }, 0);
            assert_eq!(unsafe { get(1, &mut state) }, NOT_FOUND);
            let other = std::thread::spawn(|| unsafe { get(7, &mut EntityState::default()) });
            assert_eq!(other.join().unwrap(), UNAVAILABLE);
        });
        assert_eq!(unsafe { get(7, &mut state) }, UNAVAILABLE);
    }
    #[test]
    fn bad_values_and_panics_become_status_codes() {
        let mut world = One::default();
        enter(&mut world, || unsafe {
            assert_eq!(set(7, 0, &[f32::NAN, 0., 0.]), INVALID);
            assert_eq!(set(7, 99, &[0.; 3]), INVALID);
            assert_eq!(set(7, 6, &[-1., 0., 0.]), INVALID);
            assert_eq!(set(7, 0, &[1., 2., 3.]), 0);
            let mut ids = [0; 2];
            assert_eq!(find(0, "Gracz".as_ptr(), 5, ids.as_mut_ptr(), 2), 3);
            assert_eq!(ids, [7, 8]);
            let mut name = [0; 3];
            assert_eq!(text(7, 0, name.as_mut_ptr(), 3), 5);
            assert_eq!(&name, b"Gra");
            let mut id = 0;
            assert_eq!(
                spawn(0, 0, std::ptr::null(), 0, &[0.; 3], &mut id),
                PANICKED
            );
            // The world stays connected after a contained panic.
            assert_eq!(get(7, &mut EntityState::default()), 0);
        });
        assert_eq!(world.0, Some(EntityWrite::Position([1., 2., 3.])));
    }
}
