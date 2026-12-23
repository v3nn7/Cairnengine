//! Offline A/B through the same PCM mixer used by the editor. Supply a NEW .wav destination.
use cairn_scene::scene::{BoxColliderComponent, Scene};
use cairn_sound::audio_mixer::{AudioBus, AudioMixer, VoiceParams};
use cairn_sound::environment::EnvironmentProbe;
use glam::Vec3;
use std::io::{BufWriter, Write};

fn wall(scene: &mut Scene, p: Vec3, size: Vec3) -> u64 {
    let id = scene.add_cube("Acoustic surface", p);
    let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
    e.box_collider = Some(BoxColliderComponent {
        center: Vec3::ZERO,
        size,
        is_trigger: false,
    });
    id
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dst = std::env::args_os()
        .nth(1)
        .ok_or("Pass a new .wav path for the 8-second audio comparison")?;
    let rate = 48000u32;
    let byte_len = rate * 8 * 4;
    let mut dst = BufWriter::new(
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst)?,
    );
    dst.write_all(b"RIFF")?;
    dst.write_all(&(byte_len + 36).to_le_bytes())?;
    dst.write_all(b"WAVEfmt ")?;
    dst.write_all(&16u32.to_le_bytes())?;
    dst.write_all(&1u16.to_le_bytes())?;
    dst.write_all(&2u16.to_le_bytes())?;
    dst.write_all(&rate.to_le_bytes())?;
    dst.write_all(&(rate * 4).to_le_bytes())?;
    dst.write_all(&4u16.to_le_bytes())?;
    dst.write_all(&16u16.to_le_bytes())?;
    dst.write_all(b"data")?;
    dst.write_all(&byte_len.to_le_bytes())?;
    // A repeatable three-note bell with upper harmonics makes both the filtering and the tail audible.
    let clip = (0..rate)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let beat = (t * 4.0) as usize;
            if beat > 2 {
                return 0.0;
            }
            let local = t - 0.25 * beat as f32;
            let phase = local * std::f32::consts::TAU * [440.0, 554.37, 659.26][beat];
            let attack = (local / 0.003_f32).min(1.0);
            attack
                * (-20.0 * local).exp()
                * (0.24 * phase.sin() + 0.13 * (phase * 6.0).sin() + 0.07 * (phase * 13.0).sin())
        })
        .collect();
    let mut mixer = AudioMixer::new(rate);
    let src = Vec3::new(0.6, 0.0, -4.0);
    let voice = mixer.play_voice(
        clip,
        VoiceParams {
            bus: AudioBus::Sfx,
            looping: true,
            position: Some(src),
            ..Default::default()
        },
    );
    let mut scene = Scene::default();
    scene.entities.clear();
    let mut probe = EnvironmentProbe::default();
    let mut block = [[0.0; 2]; 4800];
    for step in 0..80 {
        if step == 20 {
            wall(
                &mut scene,
                Vec3::new(-3.0, 0.0, 0.0),
                Vec3::new(0.3, 5.0, 9.0),
            );
            wall(
                &mut scene,
                Vec3::new(3.0, 0.0, 0.0),
                Vec3::new(0.3, 5.0, 9.0),
            );
            wall(
                &mut scene,
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(8.0, 0.3, 9.0),
            );
        }
        if step == 40 {
            wall(
                &mut scene,
                Vec3::new(0.0, 0.0, -2.0),
                Vec3::new(8.0, 5.0, 0.3),
            );
        }
        if step == 60 {
            scene.entities.clear();
        }
        mixer.apply_environment(probe.sample(&scene, Vec3::ZERO, &[(voice, src)], None));
        mixer.render_frames(&mut block);
        for stereo in block {
            for v in stereo {
                dst.write_all(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())?;
            }
        }
    }
    dst.flush()?;
    println!("0-2s open / 2-4s room / 4-6s behind wall / 6-8s open again");
    Ok(())
}
