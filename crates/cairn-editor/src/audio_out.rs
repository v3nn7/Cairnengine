//! Output-device thread that pulls frames from [`cairn_sound::audio_mixer::AudioMixer`].
//!
//! If the machine has no output device, the mixer still exists so Play Mode can
//! start voices without crashing. Those voices are simply never heard.

use std::sync::{Arc, Mutex};

use cairn_sound::audio_mixer::AudioMixer;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{OutputCallbackInfo, SampleFormat, Stream, StreamConfig};

pub struct AudioOutput {
    pub mixer: Arc<Mutex<AudioMixer>>,
    pub warning: Option<String>,
    _stream: Option<Stream>,
}

impl AudioOutput {
    pub fn start() -> Self {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return Self::silent("No default audio output device. Play Mode will stay silent.");
        };
        let Ok(default_config) = device.default_output_config() else {
            return Self::silent(
                "Audio device has no output configuration. Play Mode will stay silent.",
            );
        };

        let sample_rate = default_config.sample_rate().0;
        let mixer = Arc::new(Mutex::new(AudioMixer::new(sample_rate)));
        let config: StreamConfig = default_config.config();
        let channels = config.channels as usize;
        let format = default_config.sample_format();

        let stream = match format {
            SampleFormat::F32 => {
                let mix = Arc::clone(&mixer);
                let mut scratch = Vec::<[f32; 2]>::new();
                device.build_output_stream(
                    &config,
                    move |data: &mut [f32], _: &OutputCallbackInfo| {
                        write_f32(&mix, data, channels, &mut scratch);
                    },
                    |err| log::warn!("audio stream error: {err}"),
                    None,
                )
            }
            SampleFormat::I16 => {
                let mix = Arc::clone(&mixer);
                let mut scratch = Vec::<[f32; 2]>::new();
                device.build_output_stream(
                    &config,
                    move |data: &mut [i16], _: &OutputCallbackInfo| {
                        write_i16(&mix, data, channels, &mut scratch);
                    },
                    |err| log::warn!("audio stream error: {err}"),
                    None,
                )
            }
            other => {
                return Self {
                    mixer,
                    warning: Some(format!(
                        "Audio format {other:?} is not supported. Play Mode will stay silent."
                    )),
                    _stream: None,
                };
            }
        };

        match stream {
            Ok(stream) => match stream.play() {
                Ok(()) => Self {
                    mixer,
                    warning: None,
                    _stream: Some(stream),
                },
                Err(err) => Self {
                    mixer,
                    warning: Some(format!("Audio output failed to start: {err}")),
                    _stream: None,
                },
            },
            Err(err) => Self {
                mixer,
                warning: Some(format!(
                    "Audio output unavailable ({err}). Play Mode will stay silent."
                )),
                _stream: None,
            },
        }
    }

    fn silent(warning: &str) -> Self {
        Self {
            mixer: Arc::new(Mutex::new(AudioMixer::new(48_000))),
            warning: Some(warning.to_string()),
            _stream: None,
        }
    }
}

/// Fills `scratch[..frames]` from the mixer.
///
/// Uses `try_lock` so the device thread never waits on the UI. A busy or
/// poisoned mixer yields silence for this buffer instead of stalling playback.
fn pull_frames(mixer: &Mutex<AudioMixer>, scratch: &mut Vec<[f32; 2]>, frames: usize) {
    if scratch.len() < frames {
        scratch.resize(frames, [0.0; 2]);
    }
    let dest = &mut scratch[..frames];
    if frames > 0
        && let Ok(mut mix) = mixer.try_lock()
    {
        mix.render_frames(dest);
    } else {
        dest.fill([0.0; 2]);
    }
}

fn sample_for_channel(frame: [f32; 2], channel: usize, channels: usize) -> f32 {
    if channels == 1 {
        0.5 * (frame[0] + frame[1])
    } else if channel == 0 {
        frame[0]
    } else if channel == 1 {
        frame[1]
    } else {
        0.5 * (frame[0] + frame[1])
    }
}

fn write_f32(
    mixer: &Mutex<AudioMixer>,
    data: &mut [f32],
    channels: usize,
    scratch: &mut Vec<[f32; 2]>,
) {
    if channels == 0 {
        data.fill(0.0);
        return;
    }
    let frames = data.len() / channels;
    pull_frames(mixer, scratch, frames);
    for (i, frame) in scratch.iter().take(frames).enumerate() {
        for channel in 0..channels {
            data[i * channels + channel] = sample_for_channel(*frame, channel, channels);
        }
    }
    for sample in &mut data[frames * channels..] {
        *sample = 0.0;
    }
}

fn write_i16(
    mixer: &Mutex<AudioMixer>,
    data: &mut [i16],
    channels: usize,
    scratch: &mut Vec<[f32; 2]>,
) {
    if channels == 0 {
        data.fill(0);
        return;
    }
    let frames = data.len() / channels;
    pull_frames(mixer, scratch, frames);
    for (i, frame) in scratch.iter().take(frames).enumerate() {
        for channel in 0..channels {
            let sample = sample_for_channel(*frame, channel, channels).clamp(-1.0, 1.0);
            data[i * channels + channel] = (sample * i16::MAX as f32) as i16;
        }
    }
    for sample in &mut data[frames * channels..] {
        *sample = 0;
    }
}
