//! Official .NET hostfxr bridge for trusted C# behaviours. CLR stays alive; script
//! generations use collectible contexts and byte snapshots so DLLs stay writable.
mod hostfxr;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const ABI_VERSION: u32 = 1;
pub const INPUT_FORWARD: u32 = 1;
pub const INPUT_BACK: u32 = 2;
pub const INPUT_LEFT: u32 = 4;
pub const INPUT_RIGHT: u32 = 8;
pub const INPUT_JUMP: u32 = 16;
const MAX_IMAGE: u64 = 32 * 1024 * 1024;
type Result<T> = std::result::Result<T, io::Error>;
fn err(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub version: u32,
    pub input: u32,
    pub entity_id: u64,
    pub dt: f32,
    pub elapsed: f32,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            version: ABI_VERSION,
            input: 0,
            entity_id: 1,
            dt: 0.016,
            elapsed: 0.,
            position: [0.; 3],
            rotation: [0.; 3],
            scale: [1.; 3],
        }
    }
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub position_offset: [f32; 3],
    pub rotation_offset: [f32; 3],
    pub scale_mul: [f32; 3],
}
impl Default for Delta {
    fn default() -> Self {
        Self {
            position_offset: [0.; 3],
            rotation_offset: [0.; 3],
            scale_mul: [1.; 3],
        }
    }
}
impl Frame {
    fn validate(&self) -> Result<()> {
        if self.version != ABI_VERSION
            || self.entity_id == 0
            || !self.dt.is_finite()
            || self.dt < 0.
            || !self.elapsed.is_finite()
            || self
                .position
                .iter()
                .chain(&self.rotation)
                .chain(&self.scale)
                .any(|x| !x.is_finite())
        {
            return Err(err("invalid managed script frame"));
        }
        Ok(())
    }
    fn check(&self, d: &Delta) -> Result<()> {
        for n in 0..3 {
            if !(self.position[n] + d.position_offset[n]).is_finite()
                || !(self.rotation[n] + d.rotation_offset[n]).is_finite()
                || !(self.scale[n] * d.scale_mul[n]).is_finite()
            {
                return Err(err("managed script produced a non-finite transform"));
            }
        }
        Ok(())
    }
}
/// Main-thread owner. Loading user assemblies executes trusted code at process privileges.
#[derive(Clone)]
pub struct ManagedHost(Rc<hostfxr::Host>);
impl ManagedHost {
    pub fn from_bridge(assembly: &Path) -> Result<Self> {
        Ok(Self(Rc::new(hostfxr::Host::load(assembly)?)))
    }
    /// Resolve engine-owned development or installed bridge, never a project path.
    pub fn discover() -> Result<Self> {
        if let Some(p) = std::env::var_os("CAIRN_MANAGED_HOST") {
            return Self::from_bridge(&PathBuf::from(p));
        }
        let mut candidates = Vec::new();
        if let Ok(p) = std::env::current_exe()
            && let Some(base) = p.parent()
        {
            candidates.push(base.join("managed/Cairn.Managed.Host.dll"));
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        candidates.push(
            root.join("managed/Cairn.Managed.Host/bin/Release/net8.0/Cairn.Managed.Host.dll"),
        );
        candidates
            .push(root.join("managed/Cairn.Managed.Host/bin/Debug/net8.0/Cairn.Managed.Host.dll"));
        let p=candidates.into_iter().find(|p|p.is_file()).ok_or_else(||err("managed bridge unavailable; build managed/Cairn.Managed.Host or install the engine-managed bridge"))?;
        Self::from_bridge(&p)
    }
}
struct Instance {
    host: ManagedHost,
    handle: u64,
}
impl Instance {
    // SAFETY: explicitly trusted bytes. C# can run arbitrary code; not a sandbox.
    unsafe fn open(host: ManagedHost, bytes: &[u8], name: &str, frame: &Frame) -> Result<Self> {
        let handle = host.0.open(bytes, name, frame)?;
        Ok(Self { host, handle })
    }
    fn update(&self, ctx: &Frame) -> Result<Delta> {
        let d = self.host.0.tick(self.handle, ctx)?;
        ctx.check(&d)?;
        Ok(d)
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.host.0.close(self.handle);
    }
}
struct Live {
    image: Vec<u8>,
    instances: BTreeMap<u64, Instance>,
}
/// Transactional per-type generation. Successful reload resets private managed fields,
/// retains scene transform state. Failed candidate Start/Update never commits its deltas.
pub struct ManagedSlot {
    host: ManagedHost,
    path: PathBuf,
    name: String,
    generation: u64,
    live: Option<Live>,
}
impl ManagedSlot {
    pub fn new(host: ManagedHost, path: PathBuf, name: String) -> Self {
        Self {
            host,
            path,
            name,
            generation: 0,
            live: None,
        }
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn is_bound(&self, id: u64) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.instances.contains_key(&id))
    }
    pub fn detach(&mut self, id: u64) {
        if let Some(l) = &mut self.live {
            l.instances.remove(&id);
        }
    }
    pub fn update(&self, frame: &Frame) -> Result<Delta> {
        frame.validate()?;
        self.live
            .as_ref()
            .and_then(|l| l.instances.get(&frame.entity_id))
            .ok_or_else(|| err("entity not bound"))?
            .update(frame)
    }
    /// # Safety
    /// The caller explicitly trusts this project's C# code and dependencies.
    /// No arbitrary external effects can be rolled back, nor is CLR shutdown attempted.
    pub unsafe fn reload(&mut self, frames: &[Frame]) -> Result<Option<Vec<(u64, Delta)>>> {
        if frames.is_empty() {
            return Err(err("empty managed script frame"));
        }
        let mut ids = BTreeSet::new();
        for f in frames {
            f.validate()?;
            if !ids.insert(f.entity_id) {
                return Err(err("duplicate managed entity ID"));
            }
        }
        let bytes = read_image(&self.path)?;
        if self.live.as_ref().is_some_and(|l| {
            l.image == bytes && l.instances.keys().copied().eq(ids.iter().copied())
        }) {
            return Ok(None);
        }
        let mut candidate = BTreeMap::new();
        let mut deltas = vec![];
        for f in frames {
            let i = unsafe { Instance::open(self.host.clone(), &bytes, &self.name, f) }?;
            let d = i.update(f)?;
            deltas.push((f.entity_id, d));
            candidate.insert(f.entity_id, i);
        }
        if read_image(&self.path)? != bytes {
            return Err(err(
                "managed output changed during staging; old generation retained",
            ));
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| err("managed generation exhausted"))?;
        self.live = Some(Live {
            image: bytes,
            instances: candidate,
        });
        self.generation = generation;
        Ok(Some(deltas))
    }
}
fn read_image(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(err("managed image is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE {
        return Err(err("managed image exceeds 32 MiB or is empty"));
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abi_layout() {
        assert_eq!(std::mem::size_of::<Frame>(), 64);
        assert_eq!(std::mem::size_of::<Delta>(), 36);
    }
    #[test]
    #[ignore = "requires local official .NET host and compiled fixtures"]
    fn real_managed_lifecycle_and_rollback() -> Result<()> {
        let dir = PathBuf::from(
            std::env::var_os("CAIRN_MANAGED_TEST")
                .ok_or_else(|| err("CAIRN_MANAGED_TEST must identify fixture proof directory"))?,
        );
        let host = ManagedHost::from_bridge(&dir.join("host/Cairn.Managed.Host.dll"))?;
        let root = dir.join(format!("live-{}", std::process::id()));
        fs::create_dir(&root)?;
        let p = root.join("MoveCube.cs.dll");
        fs::copy(dir.join("v1/MoveCube.cs.dll"), &p)?;
        let (mut a, mut b) = (
            Frame {
                dt: 0.5,
                input: INPUT_RIGHT,
                ..Default::default()
            },
            Frame {
                entity_id: 2,
                dt: 0.5,
                ..Default::default()
            },
        );
        let mut slot = ManagedSlot::new(host, p.clone(), "MoveCube".into());
        let delta = unsafe { slot.reload(&[a, b]) }?.unwrap();
        assert_eq!(delta[0].1.position_offset, [0.5, 1., 1.]);
        assert_eq!(delta[1].1.position_offset, [0.5, 1., 0.]);
        assert!(unsafe { slot.reload(&[a, b]) }?.is_none());
        assert_eq!(slot.update(&a)?.position_offset[1], 2.);
        fs::copy(dir.join("bad/MoveCube.cs.dll"), &p)?;
        assert!(unsafe { slot.reload(&[a, b]) }.is_err());
        assert_eq!(slot.generation(), 1);
        assert_eq!(slot.update(&a)?.position_offset, [0.5, 3., 1.]);
        fs::copy(dir.join("v2/MoveCube.cs.dll"), &p)?;
        a.position[0] = 10.;
        b.position[0] = 20.;
        let d = unsafe { slot.reload(&[a, b]) }?.unwrap();
        assert_eq!(slot.generation(), 2);
        assert_eq!(d[0].1.position_offset, [1., 1., 1.]);
        slot.detach(2);
        assert!(slot.update(&b).is_err());
        drop(slot);
        fs::remove_file(p)?;
        fs::remove_dir(root)?;
        Ok(())
    }
}
