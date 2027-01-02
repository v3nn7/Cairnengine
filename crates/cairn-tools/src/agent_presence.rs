//! Ephemeral, paired, loopback-only camera presence protocol. No scene mutations or files.
use anyhow::{Context, Result, ensure};
use cairn_scene::FlyCamera;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_PACKET: usize = 2048;
const MAX_CONNECTIONS: usize = 8;
const MAX_PEERS: usize = 8;
const EXPIRY: Duration = Duration::from_secs(120);
const SOCKET_TIMEOUT: Duration = Duration::from_millis(1500);

/// Generate pairing secrets from the OS RNG. No timestamp or predictable fallback.
/// 128 random bits as hexadecimal digits.
pub fn random_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn SystemFunction036(random_buffer: *mut u8, random_buffer_length: u32) -> u8;
        }
        ensure!(
            unsafe { SystemFunction036(bytes.as_mut_ptr(), 16) } != 0,
            "OS random generator unavailable"
        );
    }
    #[cfg(unix)]
    {
        std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    }
    #[cfg(not(any(windows, unix)))]
    anyhow::bail!("Presence pairing not available on this platform");
    Ok(hex(&bytes))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn is_id(text: &str) -> bool {
    text.len() == 32
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn secret_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// A hash identifies an existing, canonical saved scene without revealing path strings.
/// Deliberately not based on scene name; two different saved scenes can have the same title.
pub fn scene_key(path: &Path) -> Result<String> {
    let canonical = path.canonicalize()?;
    ensure!(canonical.is_file(), "Presence requires a saved scene");
    let name = canonical
        .to_str()
        .context("Scene path is not representable in UTF-8")?;
    Ok(hex(&crate::sha256(name.as_bytes())))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
    pub aspect: f32,
}
impl Pose {
    pub fn from_camera(c: &FlyCamera, aspect: f32) -> Result<Self> {
        let pose = Self {
            position: c.position.to_array(),
            yaw: c.yaw.rem_euclid(std::f32::consts::TAU),
            pitch: c.pitch,
            fov: c.fov_y_radians,
            aspect,
        };
        pose.validate()?;
        Ok(pose)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.position.iter().all(|v| (-1.0e6..=1.0e6).contains(v)),
            "invalid camera position"
        );
        ensure!(
            (0.0..=std::f32::consts::TAU).contains(&self.yaw)
                && (-89.0_f32.to_radians()..=89.0_f32.to_radians()).contains(&self.pitch),
            "invalid camera orientation"
        );
        ensure!(
            (15.0_f32.to_radians()..=120.0_f32.to_radians()).contains(&self.fov)
                && (0.25..=4.0).contains(&self.aspect),
            "invalid camera projection"
        );
        Ok(())
    }
    /// A preview camera is a clone; never an authored entity or the user's camera.
    pub fn camera(&self, user: &FlyCamera) -> FlyCamera {
        FlyCamera {
            position: self.position.into(),
            yaw: self.yaw,
            pitch: self.pitch,
            fov_y_radians: self.fov,
            is_2d: false,
            ..user.clone()
        }
    }
    /// Visual guide, not the actual far clipping plane.
    pub fn frustum(&self) -> [glam::Vec3; 4] {
        let c = self.camera(&FlyCamera::default());
        let depth = 1.2;
        let y = depth * (self.fov * 0.5).tan();
        let x = y * self.aspect;
        let middle = c.position + c.forward() * depth;
        let r = c.right() * x;
        let u = c.up() * y;
        [
            middle - r - u,
            middle + r - u,
            middle + r + u,
            middle - r + u,
        ]
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    version: u32,
    token: String,
    scene: String,
    id: String,
    label: String,
    pose: Option<Pose>,
}
fn label_valid(label: &str) -> bool {
    !label.trim().is_empty()
        && label.len() <= 40
        && !label.contains("##")
        && !label.chars().any(char::is_control)
}
fn local(port: u16) -> SocketAddr {
    (Ipv4Addr::LOCALHOST, port).into()
}

#[derive(Clone)]
pub struct Publisher {
    port: u16,
    token: String,
    id: String,
    label: String,
}
impl Publisher {
    pub fn new(port: u16, token: &str, label: &str) -> Result<Self> {
        ensure!(
            port > 0 && is_id(token) && label_valid(label),
            "invalid presence pairing"
        );
        Ok(Self {
            port,
            token: token.to_owned(),
            id: random_id()?,
            label: label.to_owned(),
        })
    }
    pub fn send(&self, scene: String, pose: Option<Pose>) -> Result<()> {
        if let Some(p) = &pose {
            p.validate()?;
        }
        let data = serde_json::to_vec(&Packet {
            version: 1,
            token: self.token.clone(),
            scene,
            id: self.id.clone(),
            label: self.label.clone(),
            pose,
        })?;
        ensure!(data.len() < MAX_PACKET, "presence packet too large");
        let mut stream = TcpStream::connect_timeout(&local(self.port), SOCKET_TIMEOUT)?;
        stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
        stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;
        stream.write_all(&data)?;
        stream.write_all(b"\n")?;
        let mut ack = [0u8; 1];
        stream
            .read_exact(&mut ack)
            .context("No acknowledgement from paired editor")?;
        ensure!(
            ack == [1],
            "Editor rejected presence (pairing/scene mismatch, stale connection or full session)"
        );
        Ok(())
    }
}

pub struct Peer {
    pub label: String,
    pub pose: Pose,
    seen: Instant,
}
struct Pending {
    stream: TcpStream,
    bytes: Vec<u8>,
    created: Instant,
}
pub struct Receiver {
    listener: TcpListener,
    token: String,
    scene: String,
    peers: BTreeMap<String, Peer>,
    pending: Vec<Pending>,
}
impl Receiver {
    pub fn start(scene: String) -> Result<Self> {
        ensure!(
            scene.len() == 64 && scene.bytes().all(|c| c.is_ascii_hexdigit()),
            "invalid saved scene identifier"
        );
        let listener = TcpListener::bind(local(0))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            token: random_id()?,
            scene,
            peers: BTreeMap::new(),
            pending: Vec::new(),
        })
    }
    pub fn port(&self) -> u16 {
        self.listener.local_addr().expect("bound listener").port()
    }
    pub fn token(&self) -> &str {
        &self.token
    }
    pub fn scene(&self) -> &str {
        &self.scene
    }
    pub fn peers(&self) -> &BTreeMap<String, Peer> {
        &self.peers
    }
    fn accept_packet(&mut self, bytes: &[u8], now: Instant) -> bool {
        let Ok(packet) = serde_json::from_slice::<Packet>(bytes) else {
            return false;
        };
        if packet.version != 1
            || !secret_eq(&packet.token, &self.token)
            || packet.scene != self.scene
            || !is_id(&packet.id)
            || !label_valid(&packet.label)
        {
            return false;
        }
        if let Some(pose) = packet.pose {
            if pose.validate().is_err()
                || (!self.peers.contains_key(&packet.id) && self.peers.len() >= MAX_PEERS)
            {
                return false;
            }
            self.peers.insert(
                packet.id,
                Peer {
                    label: packet.label,
                    pose,
                    seen: now,
                },
            );
        } else {
            self.peers.remove(&packet.id);
        }
        true
    }
    /// Nonblocking bounded receive: one camera packet per connection, per-frame budget.
    pub fn poll(&mut self) {
        let now = Instant::now();
        self.peers
            .retain(|_, p| now.saturating_duration_since(p.seen) < EXPIRY);
        for _ in 0..MAX_CONNECTIONS {
            if self.pending.len() >= MAX_CONNECTIONS {
                break;
            }
            let Ok((stream, addr)) = self.listener.accept() else {
                break;
            };
            if !addr.ip().is_loopback() || stream.set_nonblocking(true).is_err() {
                continue;
            }
            self.pending.push(Pending {
                stream,
                bytes: Vec::new(),
                created: now,
            });
        }
        let mut remaining = Vec::new();
        for mut p in std::mem::take(&mut self.pending) {
            if now.saturating_duration_since(p.created) > SOCKET_TIMEOUT {
                continue;
            }
            let mut chunk = [0; 512];
            match p.stream.read(&mut chunk) {
                Ok(0) => continue,
                Ok(n) => p.bytes.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    remaining.push(p);
                    continue;
                }
                Err(_) => continue,
            }
            if p.bytes.len() > MAX_PACKET {
                continue;
            }
            if let Some(end) = p.bytes.iter().position(|&b| b == b'\n') {
                let accepted = end + 1 == p.bytes.len() && self.accept_packet(&p.bytes[..end], now);
                let _ = p.stream.write_all(&[u8::from(accepted)]);
            } else {
                remaining.push(p);
            }
        }
        self.pending = remaining;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key() -> String {
        "1".repeat(64)
    }
    fn test_roundtrip(r: &mut Receiver, p: Publisher, k: String, v: Option<Pose>) -> bool {
        let handle = std::thread::spawn(move || p.send(k, v).is_ok());
        let start = Instant::now();
        while !handle.is_finished() && start.elapsed() < SOCKET_TIMEOUT + Duration::from_secs(1) {
            r.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        handle.join().unwrap()
    }
    #[test]
    fn paired_camera_roundtrip_scene_isolation_and_disconnect() {
        let mut r = Receiver::start(key()).unwrap();
        let p = Publisher::new(r.port(), r.token(), "Agent one").unwrap();
        let user = FlyCamera::default();
        let c = FlyCamera {
            position: glam::Vec3::new(1., 2., 3.),
            ..user.clone()
        };
        let pose = Pose::from_camera(&c, 16. / 9.).unwrap();
        assert!(test_roundtrip(&mut r, p.clone(), key(), Some(pose.clone())));
        assert_eq!(r.peers().len(), 1);
        assert_eq!(&r.peers().values().next().unwrap().pose, &pose);
        assert_eq!(pose.camera(&user).position, c.position);
        assert_ne!(user.position, c.position);
        assert!(pose.frustum().iter().all(|p| p.is_finite()));
        let wrong = Publisher::new(r.port(), &"f".repeat(32), "Wrong").unwrap();
        assert!(!test_roundtrip(&mut r, wrong, key(), Some(pose.clone())));
        assert!(!test_roundtrip(
            &mut r,
            p.clone(),
            "2".repeat(64),
            Some(pose)
        ));
        assert_eq!(r.peers().len(), 1);
        assert!(test_roundtrip(&mut r, p, key(), None));
        assert!(r.peers().is_empty());
    }
    #[test]
    fn bounded_pose_rejects_bad_data() {
        let mut p = Pose::from_camera(&FlyCamera::default(), 1.0).unwrap();
        p.position[0] = f32::NAN;
        assert!(p.validate().is_err());
        p.position[0] = 0.;
        p.aspect = 99.;
        assert!(p.validate().is_err());
    }
}
