//! Timed playback with the same two-frame queue limit as the desktop
//! surface. Include CPU frame production and the last GPU completion.
//! Keep the synchronized, single-frame probes for latency comparisons.
use super::*;
use std::fmt::Write as _;

const STRIDE: u64 = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;

pub(super) fn measure(
    gpu: &GpuContext,
    r: &mut SceneRenderer,
    target: &OffscreenTarget,
    source: &Scene,
    out: &Path,
) -> anyhow::Result<()> {
    let device = &gpu.device;
    let queue = &gpu.queue;
    anyhow::ensure!(
        device.features().contains(wgpu::Features::TIMESTAMP_QUERY),
        "Playback measurement requires GPU timestamps"
    );
    let ticks = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("Alder Vale whole frame"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Playback GPU times"),
            size: STRIDE * 150,
            usage,
            mapped_at_creation: false,
        })
    };
    let resolve = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let mark = |encoder: &mut wgpu::CommandEncoder, first: bool| {
        let _pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Playback boundary"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &ticks,
                beginning_of_pass_write_index: first.then_some(0),
                end_of_pass_write_index: (!first).then_some(1),
            }),
        });
    };
    let mut csv = String::from("route,frame,gpu_ms\n");
    let mut totals = Vec::new();
    let mut elapsed = 0.;
    let report = |name: &str, times: &[f64], seconds: f64| {
        let mut ordered = times.to_vec();
        ordered.sort_by(f64::total_cmp);
        let n = times.len();
        let slow = times.iter().filter(|&&ms| ms > 1000. / 60.).count();
        println!(
            "Playback {name}, {n} frames, {:.2} FPS wall, GPU avg {:.2} ms, p95 {:.2} ms, max {:.2} ms, {slow} over budget",
            n as f64 / seconds,
            times.iter().sum::<f64>() / n as f64,
            ordered[(95 * n).div_ceil(100) - 1],
            ordered[n - 1]
        );
    };
    for (route, name) in ["river", "rain", "mirror", "walk", "understory", "birch"]
        .into_iter()
        .enumerate()
    {
        let n: usize = if route < 3 { 150 } else { 120 };
        let mut scene = source.clone();
        if route == 0 {
            scene.forest.as_mut().unwrap().rain = 0.56;
        } else if route < 3 {
            sun_shower(&mut scene);
        }
        let mut encode = |frame: usize, timed: bool| -> anyhow::Result<_> {
            let t = frame as f32 / (n - 1) as f32;
            let (camera, time) = match route {
                0 => (river_camera(frame), frame as f64 / 60.),
                1 | 2 => (shower_camera(t, route == 2), 8. * frame as f64 / 150.),
                3 => (walk_camera(&scene, t, 1.58, 0.23), (frame + 8) as f64 / 30.),
                4 => (understory_camera(&scene, t), (frame + 8) as f64 / 30.),
                _ => (bark_camera(&scene, t)?, (frame + 8) as f64 / 30.),
            };
            let mut enc = device.create_command_encoder(&Default::default());
            if timed {
                mark(&mut enc, true);
            }
            r.set_pose_time(Some(time));
            r.set_water_time(Some(time));
            r.render_to_view(
                device,
                queue,
                &mut enc,
                &target.view,
                &target.depth.view,
                target.width,
                target.height,
                &camera,
                &scene,
            );
            if timed {
                mark(&mut enc, false);
                enc.resolve_query_set(&ticks, 0..2, &resolve, frame as u64 * STRIDE);
            }
            Ok(queue.submit([enc.finish()]))
        };
        for _ in 0..8 {
            encode(0, false)?;
            device.poll(wgpu::PollType::wait_indefinitely())?;
        }
        let mut previous = None;
        let start = Instant::now();
        for frame in 0..n {
            let current = encode(frame, true)?;
            if let Some(submission) = previous.replace(current) {
                device.poll(wgpu::PollType::Wait {
                    submission_index: Some(submission),
                    timeout: None,
                })?;
            }
        }
        device.poll(wgpu::PollType::wait_indefinitely())?;
        let seconds = start.elapsed().as_secs_f64();
        elapsed += seconds;
        let mut enc = device.create_command_encoder(&Default::default());
        let bytes = n as u64 * STRIDE;
        enc.copy_buffer_to_buffer(&resolve, 0, &read, 0, bytes);
        queue.submit([enc.finish()]);
        let slice = read.slice(..bytes);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| tx.send(res).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let mut times = Vec::with_capacity(n);
        {
            let data = slice.get_mapped_range()?;
            let (records, remainder) = data.as_chunks::<{ STRIDE as usize }>();
            anyhow::ensure!(remainder.is_empty() && records.len() == n);
            for (frame, record) in records.iter().enumerate() {
                let a = u64::from_le_bytes(record[0..8].try_into()?);
                let b = u64::from_le_bytes(record[8..16].try_into()?);
                anyhow::ensure!(b > a, "Invalid timestamp on {name} frame {frame}");
                let ms = (b - a) as f64 * f64::from(queue.get_timestamp_period()) / 1e6;
                writeln!(csv, "{name},{frame},{ms:.6}")?;
                times.push(ms);
            }
        }
        read.unmap();
        report(name, &times, seconds);
        totals.extend(times);
    }
    report("total", &totals, elapsed);
    std::fs::write(out.join("playback.csv"), csv)?;
    Ok(())
}
