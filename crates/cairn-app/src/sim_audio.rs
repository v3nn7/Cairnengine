//! Offline spatial mix for a fixed 60 Hz simulation. No device, window or sleep.
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use cairn_scene::Scene;
use cairn_sound::acoustics::{AcousticsWorld, ReverbParams, ReverbZone};
use cairn_sound::audio_mixer::{AudioMixer, MixerListener, VoiceParams};
use cairn_sound::environment::EnvironmentProbe;
use cairn_sound::next_59_audio_zones::{ListenerBlend, Portal, RoomBox, ZoneLayout};
use cairn_sound::{decode_wav, resample_mono};
use glam::Vec3;
use serde::Deserialize;

const RATE: u32 = 48_000;
const BLOCK: usize = (RATE / 60) as usize;
const BYTES_PER_FRAME: u32 = 4;
const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;
// Bounding the decoded working set also prevents an invalid resampling ratio
// from requesting unbounded memory before mixing the first frame.
const MAX_MONO_SAMPLES: u64 = 32 * 1024 * 1024;

/// Optional project-local audio-zones.json. Absent means automatic geometry inference.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ZoneConfig {
    #[serde(default)]
    default_reverb: ReverbParams,
    #[serde(default)]
    zones: Vec<ReverbZone>,
    #[serde(default)]
    rooms: Vec<RoomConfig>,
    #[serde(default)]
    portals: Vec<PortalConfig>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoomConfig {
    zone: u64,
    min: [f32; 3],
    max: [f32; 3],
    fade: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PortalConfig {
    id: u64,
    zones: [u64; 2],
    center: [f32; 3],
    normal: [f32; 3],
    up: [f32; 3],
    half_extents: [f32; 3],
    openness: f32,
}
struct AuthoredZones {
    world: AcousticsWorld,
    layout: ZoneLayout,
    blend: ListenerBlend,
}
impl AuthoredZones {
    fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join("audio-zones.json");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let config: ZoneConfig =
            serde_json::from_slice(&bytes).with_context(|| format!("decode {}", path.display()))?;
        let mut world = AcousticsWorld::new();
        world.default_reverb = config.default_reverb;
        let mut layout = ZoneLayout::default();
        for zone in config.zones {
            ensure!(
                world.zone(zone.id).is_none(),
                "duplicate audio zone {}",
                zone.id
            );
            ensure!(
                zone.center.is_finite()
                    && zone.inner_radius >= 0.0
                    && zone.outer_radius >= zone.inner_radius,
                "invalid zone geometry"
            );
            world.add_zone(zone);
        }
        for room in config.rooms {
            ensure!(
                world.zone(room.zone).is_some(),
                "unknown room zone {}",
                room.zone
            );
            let shape = RoomBox::new(room.min.into(), room.max.into(), room.fade)
                .context("invalid room bounds")?;
            ensure!(
                layout.rooms.insert(room.zone, shape).is_none(),
                "duplicate room zone"
            );
        }
        for p in config.portals {
            ensure!(
                p.zones.iter().all(|&id| world.zone(id).is_some())
                    && (0.0..=1.0).contains(&p.openness),
                "invalid portal zone or openness"
            );
            let mut portal = Portal::new(
                p.zones,
                p.center.into(),
                p.normal.into(),
                p.up.into(),
                p.half_extents.into(),
            )
            .context("invalid portal geometry")?;
            portal.openness = p.openness;
            ensure!(
                layout.portals.insert(p.id, portal).is_none(),
                "duplicate portal ID"
            );
        }
        Ok(Some(Self {
            world,
            layout,
            blend: ListenerBlend::new(0.12),
        }))
    }
}

pub(super) struct SimAudio {
    writer: BufWriter<File>,
    mixer: AudioMixer,
    probe: EnvironmentProbe,
    zones: Option<AuthoredZones>,
    sources: Vec<(u64, u64)>, // authored entity -> mixer voice
    positions: Vec<(u64, Vec3)>,
    pcm: [[f32; 2]; BLOCK],
    bytes: [u8; BLOCK * 4],
}

impl SimAudio {
    pub fn set_project_mix(&mut self, a: &cairn_tools::project_settings::Audio) {
        use cairn_sound::audio_mixer::AudioBus::*;
        for (bus, gain) in [
            (Master, a.master),
            (Music, a.music),
            (Sfx, a.sfx),
            (Ui, a.ui),
        ] {
            self.mixer.set_bus_gain(bus, gain);
        }
    }

    pub fn new(scene: &Scene, root: &Path, path: &Path, frames: u32) -> Result<Self> {
        let data = frames
            .checked_mul(BLOCK as u32 * BYTES_PER_FRAME)
            .filter(|&n| n <= u32::MAX - 36)
            .context("requested audio exceeds RIFF/WAV size limit")?;
        let root = root
            .canonicalize()
            .context("resolve project audio directory")?;
        let zones = AuthoredZones::load(&root)?;
        let mut mixer = AudioMixer::new(RATE);
        let mut sources = Vec::new();
        let mut total_samples = 0u64;
        for entity in &scene.entities {
            let Some(source) = entity
                .audio_source
                .as_ref()
                .filter(|s| s.play_on_awake && !s.clip.trim().is_empty())
            else {
                continue;
            };
            let clip_path = root.join(&source.clip).canonicalize().with_context(|| {
                format!("resolve audio clip '{}' for {}", source.clip, entity.name)
            })?;
            ensure!(
                clip_path.starts_with(&root),
                "audio clip '{}' is outside the project/scene directory",
                source.clip
            );
            let meta = clip_path.metadata()?;
            ensure!(
                meta.is_file() && meta.len() <= MAX_INPUT_BYTES,
                "invalid or oversized WAV: {}",
                clip_path.display()
            );
            let clip = decode_wav(&std::fs::read(&clip_path)?)
                .with_context(|| format!("decode {}", clip_path.display()))?;
            ensure!(
                clip.sample_rate > 0 && !clip.samples.is_empty(),
                "invalid WAV: {}",
                clip_path.display()
            );
            let count =
                (clip.samples.len() as u64 * u64::from(RATE) / u64::from(clip.sample_rate)).max(1);
            total_samples = total_samples.saturating_add(count);
            ensure!(
                total_samples <= MAX_MONO_SAMPLES,
                "scene exceeds the offline mix source budget"
            );
            let voice = mixer.play_voice(
                resample_mono(&clip.samples, clip.sample_rate, RATE),
                VoiceParams {
                    position: Some(scene.world_position(entity.id)),
                    gain: source.volume.clamp(0.0, 1.0),
                    looping: source.looping,
                    ..VoiceParams::default()
                },
            );
            sources.push((entity.id, voice));
        }
        let mut writer = BufWriter::new(File::create_new(path).with_context(|| {
            format!(
                "create new audio output {} (will not overwrite)",
                path.display()
            )
        })?);
        writer.write_all(b"RIFF")?;
        writer.write_all(&(36 + data).to_le_bytes())?;
        writer.write_all(b"WAVEfmt ")?;
        writer.write_all(&16u32.to_le_bytes())?;
        writer.write_all(&1u16.to_le_bytes())?;
        writer.write_all(&2u16.to_le_bytes())?;
        writer.write_all(&RATE.to_le_bytes())?;
        writer.write_all(&(RATE * BYTES_PER_FRAME).to_le_bytes())?;
        writer.write_all(&(BYTES_PER_FRAME as u16).to_le_bytes())?;
        writer.write_all(&16u16.to_le_bytes())?;
        writer.write_all(b"data")?;
        writer.write_all(&data.to_le_bytes())?;
        Ok(Self {
            writer,
            mixer,
            probe: Default::default(),
            zones,
            sources,
            positions: Vec::new(),
            pcm: [[0.0; 2]; BLOCK],
            bytes: [0; BLOCK * 4],
        })
    }

    pub fn step(&mut self, scene: &Scene, listener: Option<u64>, frame: u32) -> Result<()> {
        let listener = listener.map_or_else(MixerListener::default, |id| {
            let m = scene.world_matrix(id);
            MixerListener::new(m.transform_point3(Vec3::ZERO), m.transform_vector3(Vec3::X))
        });
        self.mixer.set_listener(listener);
        self.positions.clear();
        self.sources.retain(|(entity, voice)| {
            let pos = scene.world_position(*entity);
            if self.mixer.set_voice_position(*voice, Some(pos)) {
                self.positions.push((*voice, pos));
                true
            } else {
                false
            }
        });
        if frame.is_multiple_of(8) && (!self.positions.is_empty() || self.zones.is_some()) {
            let zones = self.zones.as_mut().map(|z| {
                z.blend
                    .update(&z.world, &z.layout, listener.position, 8.0 / 60.0)
            });
            let env = self
                .probe
                .sample(scene, listener.position, &self.positions, zones);
            self.mixer.apply_environment(env);
        }
        self.mixer.render_frames(&mut self.pcm);
        for (frame, bytes) in self.pcm.iter().zip(self.bytes.as_chunks_mut::<4>().0) {
            for (s, dst) in frame.iter().zip(bytes.as_chunks_mut::<2>().0) {
                dst.copy_from_slice(
                    &((s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16).to_le_bytes(),
                );
            }
        }
        self.writer.write_all(&self.bytes)?;
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.writer.flush()?;
        Ok(())
    }
}
