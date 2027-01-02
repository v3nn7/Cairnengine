//! Source-controlled settings for one project. Never read or update personal preferences.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;

pub const FILENAME: &str = "project-settings.json";
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Performance,
    Balanced,
    #[default]
    Quality,
}

impl Quality {
    /// TAA, local-light shadows, reflection probes. Defaults match SceneRenderer::new.
    pub fn features(self) -> [bool; 3] {
        match self {
            Self::Performance => [false, false, false],
            Self::Balanced => [true, false, true],
            Self::Quality => [true, true, true],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Physics {
    pub gravity: [f32; 3],
    pub tick_hz: u16,
    pub max_steps: u8,
}

impl Default for Physics {
    fn default() -> Self {
        Self {
            gravity: [0., -9.81, 0.],
            tick_hz: 60,
            max_steps: 8,
        }
    }
}

impl Physics {
    pub fn dt(&self) -> f32 {
        1.0 / f32::from(self.tick_hz.clamp(10, 240))
    }
    /// Accumulate fractional time while capping catch-up after a stall. Drop whole
    /// overdue steps, not fractional phase. Called only while simulation is running.
    pub fn steps(&self, remainder: &mut f64, elapsed: f32) -> u8 {
        if !elapsed.is_finite() || elapsed <= 0. {
            return 0;
        }
        let period = 1.0 / f64::from(self.tick_hz.clamp(10, 240));
        let total = *remainder + f64::from(elapsed);
        let count = (total / period).floor();
        *remainder = total % period;
        count.min(f64::from(self.max_steps.clamp(1, 16))) as u8
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audio {
    pub master: f32,
    pub music: f32,
    pub sfx: f32,
    pub ui: f32,
}
impl Default for Audio {
    fn default() -> Self {
        Self {
            master: 1.,
            music: 1.,
            sfx: 1.,
            ui: 1.,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Input {
    pub look_scale: f32,
    pub invert_y: bool,
}
impl Default for Input {
    fn default() -> Self {
        Self {
            look_scale: 1.,
            invert_y: false,
        }
    }
}
impl Input {
    pub fn scaled(&self, delta: [f32; 2]) -> [f32; 2] {
        [
            delta[0] * self.look_scale,
            delta[1] * self.look_scale * if self.invert_y { -1. } else { 1. },
        ]
    }
}

/// Optional spatial DRS in the native desktop player only. It never changes
/// Editor Scene/Game view, deterministic captures or authored scene data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopDrs {
    pub enabled: bool,
    pub target_fps: u16,
    pub min_percent: u8,
}
impl Default for DesktopDrs {
    fn default() -> Self {
        Self {
            enabled: false,
            target_fps: 60,
            min_percent: 60,
        }
    }
}
impl DesktopDrs {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn controller_config(&self) -> Result<cairn_base::dynamic_resolution::Config> {
        ensure!(
            (30..=120).contains(&self.target_fps),
            "desktop DRS GPU budget must be 30â€“120 FPS"
        );
        let config = cairn_base::dynamic_resolution::Config {
            target_gpu_ms: 1000.0 / f32::from(self.target_fps),
            min_percent: self.min_percent,
            max_percent: 100,
        };
        config
            .validate()
            .map_err(|e| anyhow::anyhow!("invalid desktop DRS scale: {e:?}"))?;
        Ok(config)
    }
    /// Explicit arguments override only enablement, never the saved bounds.
    pub fn active_config(
        &self,
        override_enabled: Option<bool>,
    ) -> Result<Option<cairn_base::dynamic_resolution::Config>> {
        let config = self.controller_config()?;
        Ok(override_enabled.unwrap_or(self.enabled).then_some(config))
    }
}

/// Renders at half resolution and doubles it with a CuNNy network in the desktop player.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NeuralUpscaling {
    pub enabled: bool,
    /// Model file. Empty selects the default one. See `third_party/cunny/README.md`.
    pub model: String,
}
impl NeuralUpscaling {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Authored local irradiance-volume GI. A scene without that local volume does
/// not gain GI from these preferences, and streams retain their own spacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LocalDiffuse {
    pub spacing_m: u8,
    pub sky_bounce: bool,
}
impl Default for LocalDiffuse {
    fn default() -> Self {
        Self {
            spacing_m: 2,
            sky_bounce: false,
        }
    }
}
impl LocalDiffuse {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettings {
    pub schema_version: u32,
    #[serde(default)]
    pub quality: Quality,
    #[serde(default, skip_serializing_if = "DesktopDrs::is_default")]
    pub desktop_drs: DesktopDrs,
    #[serde(default, skip_serializing_if = "NeuralUpscaling::is_default")]
    pub neural_upscaling: NeuralUpscaling,
    #[serde(default, skip_serializing_if = "LocalDiffuse::is_default")]
    pub local_diffuse: LocalDiffuse,
    #[serde(default)]
    pub physics: Physics,
    #[serde(default)]
    pub audio: Audio,
    #[serde(default)]
    pub input: Input,
    #[serde(default = "initial_layers")]
    pub layers: Vec<String>,
}
fn initial_layers() -> Vec<String> {
    vec!["Default".into()]
}
impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            quality: Default::default(),
            desktop_drs: Default::default(),
            neural_upscaling: Default::default(),
            local_diffuse: Default::default(),
            physics: Default::default(),
            audio: Default::default(),
            input: Default::default(),
            layers: initial_layers(),
        }
    }
}

impl ProjectSettings {
    /// Upgrade when a user explicitly edits the new options. Never migrate
    /// merely by opening a legacy project or force a feature on.
    pub fn prepare_schema(&mut self) {
        if self.schema_version == 1
            && (!self.desktop_drs.is_default()
                || !self.local_diffuse.is_default()
                || !self.neural_upscaling.is_default())
        {
            self.schema_version = 2;
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.schema_version, 1 | 2),
            "unsupported project settings schema {}",
            self.schema_version
        );
        ensure!(
            self.schema_version == 2
                || (self.desktop_drs.is_default()
                    && self.local_diffuse.is_default()
                    && self.neural_upscaling.is_default()),
            "desktop DRS/local GI options require project settings schema 2"
        );
        self.desktop_drs.controller_config()?;
        ensure!(
            matches!(self.local_diffuse.spacing_m, 1 | 2),
            "local diffuse spacing must be one or two metres"
        );
        ensure!(
            self.physics
                .gravity
                .iter()
                .all(|v| (-1000.0..=1000.0).contains(v)),
            "gravity must be finite and within ±1000"
        );
        ensure!(
            (10..=240).contains(&self.physics.tick_hz)
                && (1..=16).contains(&self.physics.max_steps),
            "expected 10–240 Hz and 1–16 steps"
        );
        ensure!(
            [
                self.audio.master,
                self.audio.music,
                self.audio.sfx,
                self.audio.ui
            ]
            .iter()
            .all(|v| (0.0..=1.0).contains(v)),
            "bus gain must be within 0–1"
        );
        ensure!(
            (0.05..=10.).contains(&self.input.look_scale),
            "look scale must be within 0.05–10"
        );
        ensure!(
            (1..=32).contains(&self.layers.len()) && self.layers[0] == "Default",
            "expected Default and at most 31 additional layers"
        );
        let mut names = BTreeSet::new();
        for n in &self.layers {
            ensure!(
                !n.is_empty()
                    && n.trim() == n
                    && n.len() <= 48
                    && !n.chars().any(char::is_control)
                    && names.insert(n.to_lowercase()),
                "invalid or duplicate layer {n:?}"
            );
        }
        Ok(())
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= MAX_BYTES, "{FILENAME} exceeds 64 KiB");
        let result: Self = serde_json::from_slice(bytes).context(FILENAME)?;
        result.validate()?;
        Ok(result)
    }
}

/// A missing sidecar is normal for old projects. Other errors must be shown,
/// never treated as permission to overwrite the unreadable file.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub value: ProjectSettings,
    original: Option<Vec<u8>>,
}
fn read(root: &Path) -> Result<Option<Vec<u8>>> {
    let path = root.join(FILENAME);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context(FILENAME),
    };
    ensure!(
        meta.is_file() && meta.len() <= MAX_BYTES as u64,
        "{FILENAME} must be a regular file <=64 KiB"
    );
    let mut bytes = Vec::new();
    fs::File::open(&path)?
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "{FILENAME} exceeds 64 KiB");
    Ok(Some(bytes))
}
impl Snapshot {
    /// Legacy projects keep their old simulation cadence until settings are first saved.
    pub fn is_saved(&self) -> bool {
        self.original.is_some()
    }
    pub fn load(root: &Path) -> Result<Self> {
        let original = read(root)?;
        let value = original
            .as_deref()
            .map(ProjectSettings::from_bytes)
            .transpose()?
            .unwrap_or_default();
        Ok(Self { value, original })
    }
    pub fn save(&mut self, root: &Path, next: &ProjectSettings) -> Result<()> {
        let mut next = next.clone();
        next.prepare_schema();
        next.validate()?;
        ensure!(
            read(root)? == self.original,
            "project settings changed on disk; reload before saving"
        );
        let mut bytes = serde_json::to_vec_pretty(&next)?;
        bytes.push(b'\n');
        cairn_base::atomic_write(&root.join(FILENAME), &bytes)?;
        self.original = Some(bytes);
        self.value = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tolerate_partial_v1_not_unknown_or_new_schema() {
        assert_eq!(
            ProjectSettings::from_bytes(br#"{"schema_version":1}"#).unwrap(),
            ProjectSettings::default()
        );
        for v in [
            r#"{}"#,
            r#"{"schema_version":3}"#,
            r#"{"schema_version":1,"new_key":1}"#,
            r#"{"schema_version":1,"physics":{"tick_hz":0}}"#,
        ] {
            assert!(ProjectSettings::from_bytes(v.as_bytes()).is_err());
        }
        assert!(ProjectSettings::from_bytes(&vec![0; MAX_BYTES + 1]).is_err());
    }
    #[test]
    fn drs_and_gi_defaults_preserve_legacy_and_validate_explicit_schema() {
        let old = ProjectSettings::from_bytes(br#"{"schema_version":1}"#).unwrap();
        assert_eq!(old.desktop_drs.active_config(None).unwrap(), None);
        assert!(old.desktop_drs.active_config(Some(true)).unwrap().is_some());
        assert_eq!(old.local_diffuse, LocalDiffuse::default());
        let serialized = serde_json::to_value(&old).unwrap();
        assert!(serialized.get("desktop_drs").is_none());
        assert!(serialized.get("local_diffuse").is_none());
        let mut explicit = old;
        explicit.desktop_drs = DesktopDrs {
            enabled: true,
            target_fps: 40,
            min_percent: 75,
        };
        explicit.local_diffuse = LocalDiffuse {
            spacing_m: 1,
            sky_bounce: true,
        };
        assert!(
            explicit.validate().is_err(),
            "v1 must not silently acquire new settings"
        );
        explicit.prepare_schema();
        assert_eq!(explicit.schema_version, 2);
        let config = explicit.desktop_drs.active_config(None).unwrap().unwrap();
        assert_eq!(config.target_gpu_ms, 25.0);
        assert_eq!(config.min_percent, 75);
        assert_eq!(
            explicit.desktop_drs.active_config(Some(false)).unwrap(),
            None
        );
        let decoded = ProjectSettings::from_bytes(&serde_json::to_vec(&explicit).unwrap()).unwrap();
        assert_eq!(decoded, explicit);
        assert!(
            ProjectSettings::from_bytes(br#"{"schema_version":1,"desktop_drs":{"enabled":true}}"#)
                .is_err()
        );
        assert!(
            ProjectSettings::from_bytes(br#"{"schema_version":2,"desktop_drs":{"target_fps":0}}"#)
                .is_err()
        );
        assert!(
            ProjectSettings::from_bytes(
                br#"{"schema_version":2,"desktop_drs":{"min_percent":51}}"#
            )
            .is_err()
        );
        assert!(
            ProjectSettings::from_bytes(br#"{"schema_version":2,"local_diffuse":{"spacing_m":0}}"#)
                .is_err()
        );
    }
    #[test]
    fn stable_bounded_schedule() {
        let p = Physics::default();
        let mut r = 0.;
        let times: usize = (0..240).map(|_| p.steps(&mut r, 1. / 120.) as usize).sum();
        assert_eq!(times, 120);
        assert_eq!(p.steps(&mut r, 1.), 8);
        assert_eq!(p.steps(&mut r, f32::NAN), 0);
    }
    #[test]
    fn input_audio_and_layer_validation() {
        let mut p = ProjectSettings {
            input: Input {
                look_scale: 2.,
                invert_y: true,
            },
            ..Default::default()
        };
        assert_eq!(p.input.scaled([2., 3.]), [4., -6.]);
        p.layers.push("default".into());
        assert!(p.validate().is_err());
        p.layers.pop();
        p.audio.master = f32::NAN;
        assert!(p.validate().is_err());
        assert_ne!(Quality::Performance.features(), Quality::Quality.features());
    }
    #[test]
    fn legacy_missing_roundtrip_and_external_edit() {
        let root = std::env::temp_dir().join(format!(
            "cairn-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let mut a = Snapshot::load(&root).unwrap();
        assert!(!root.join(FILENAME).exists());
        let mut b = a.clone();
        let mut next = a.value.clone();
        next.physics.tick_hz = 120;
        a.save(&root, &next).unwrap();
        assert_eq!(Snapshot::load(&root).unwrap().value, next);
        assert!(b.save(&root, &ProjectSettings::default()).is_err());
        fs::write(root.join(FILENAME), b"invalid").unwrap();
        assert!(Snapshot::load(&root).is_err());
        assert!(a.save(&root, &next).is_err());
        assert_eq!(fs::read(root.join(FILENAME)).unwrap(), b"invalid");
        fs::remove_file(root.join(FILENAME)).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
