//! Minimal RIFF/WAVE reader for PCM 16-bit and IEEE float 32-bit clips.
//!
//! Stereo files are mixed down to mono. Playback devices resample with
//! [`resample_mono`] when the clip rate does not match the output device.

use anyhow::{Result, bail};

/// Decoded mono PCM in the `-1.0..=1.0` range, at the file's sample rate.
#[derive(Debug, Clone, PartialEq)]
pub struct WavClip {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

/// Decodes a `.wav` file from memory.
pub fn decode_wav(bytes: &[u8]) -> Result<WavClip> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("not a RIFF WAVE file");
    }

    let mut offset = 12usize;
    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits = 0u16;
    let mut data: Option<&[u8]> = None;

    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        offset += 8;
        if offset + size > bytes.len() {
            bail!("WAVE chunk extends past the end of the file");
        }
        let chunk = &bytes[offset..offset + size];
        if id == b"fmt " {
            if chunk.len() < 16 {
                bail!("fmt chunk is too small");
            }
            audio_format = u16::from_le_bytes(chunk[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(chunk[2..4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
            bits = u16::from_le_bytes(chunk[14..16].try_into().unwrap());
        } else if id == b"data" {
            data = Some(chunk);
        }
        offset += size;
        if size % 2 == 1 {
            offset += 1;
        }
    }

    let data = data.ok_or_else(|| anyhow::anyhow!("WAVE file has no data chunk"))?;
    if sample_rate == 0 || channels == 0 || channels > 2 {
        bail!("unsupported WAVE layout (channels={channels}, rate={sample_rate})");
    }

    let samples = match (audio_format, bits) {
        (1, 16) => decode_pcm16(data, channels as usize)?,
        (3, 32) => decode_f32(data, channels as usize)?,
        _ => bail!("unsupported WAVE format {audio_format} at {bits} bits"),
    };

    Ok(WavClip {
        sample_rate,
        samples,
    })
}

fn decode_pcm16(data: &[u8], channels: usize) -> Result<Vec<f32>> {
    let frame = channels * 2;
    if frame == 0 || !data.len().is_multiple_of(frame) {
        bail!("PCM16 data length is not a whole number of frames");
    }
    let mut out = Vec::with_capacity(data.len() / frame);
    for frame_bytes in data.chunks_exact(frame) {
        let mut sum = 0.0f32;
        for ch in 0..channels {
            let i = ch * 2;
            let sample = i16::from_le_bytes(frame_bytes[i..i + 2].try_into().unwrap());
            sum += sample as f32 / 32768.0;
        }
        out.push(sum / channels as f32);
    }
    Ok(out)
}

fn decode_f32(data: &[u8], channels: usize) -> Result<Vec<f32>> {
    let frame = channels * 4;
    if frame == 0 || !data.len().is_multiple_of(frame) {
        bail!("float32 data length is not a whole number of frames");
    }
    let mut out = Vec::with_capacity(data.len() / frame);
    for frame_bytes in data.chunks_exact(frame) {
        let mut sum = 0.0f32;
        for ch in 0..channels {
            let i = ch * 4;
            let sample = f32::from_le_bytes(frame_bytes[i..i + 4].try_into().unwrap());
            sum += if sample.is_finite() { sample } else { 0.0 };
        }
        out.push(sum / channels as f32);
    }
    Ok(out)
}

/// Linearly resamples mono audio from `from_rate` to `to_rate`.
pub fn resample_mono(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if samples.is_empty() || from_rate == 0 || to_rate == 0 || from_rate == to_rate {
        return samples.to_vec();
    }
    let out_len =
        ((samples.len() as u64 * u64::from(to_rate)) / u64::from(from_rate)).max(1) as usize;
    let mut out = Vec::with_capacity(out_len);
    let last = samples.len() - 1;
    for i in 0..out_len {
        let src = i as f64 * f64::from(from_rate) / f64::from(to_rate);
        let i0 = (src.floor() as usize).min(last);
        let i1 = (i0 + 1).min(last);
        let t = (src - i0 as f64) as f32;
        out.push(samples[i0] + (samples[i1] - samples[i0]) * t);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pcm16_mono() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.extend_from_slice(&0i16.to_le_bytes());
        bytes.extend_from_slice(&16384i16.to_le_bytes());
        let size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());

        let clip = decode_wav(&bytes).unwrap();
        assert_eq!(clip.sample_rate, 8000);
        assert_eq!(clip.samples.len(), 2);
        assert!(clip.samples[0].abs() < 1e-4);
        assert!((clip.samples[1] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn decodes_pcm16_stereo_to_mono() {
        // Interleaved stereo: silence, then full-scale left with a silent right.
        // Mixdown is the channel average, so the second frame is about 0.5.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&44100u32.to_le_bytes());
        bytes.extend_from_slice(&176400u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&0i16.to_le_bytes());
        bytes.extend_from_slice(&0i16.to_le_bytes());
        bytes.extend_from_slice(&32767i16.to_le_bytes());
        bytes.extend_from_slice(&0i16.to_le_bytes());
        let size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());

        let clip = decode_wav(&bytes).unwrap();
        assert_eq!(clip.sample_rate, 44100);
        assert_eq!(clip.samples.len(), 2);
        assert!(clip.samples[0].abs() < 1e-4);
        assert!((clip.samples[1] - 0.5).abs() < 1e-3);
    }
}
