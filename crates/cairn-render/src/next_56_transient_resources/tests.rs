use super::*;
use crate::transient_pool::TransientImageDesc;
use wgpu::{BufferUsages as B, Features, Limits, TextureFormat as F, TextureUsages as U};

const VIEW: Viewport = Viewport {
    width: 8,
    height: 4,
};
const NEXT: Viewport = Viewport {
    width: 4,
    height: 8,
};

fn image() -> TextureDesc {
    TransientImageDesc {
        width: VIEW.width,
        height: VIEW.height,
        format: F::Rgba8Unorm,
        usage: U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
    }
    .into()
}

fn buffer(size: u64) -> Desc {
    Desc::Buffer(BufferDesc {
        size,
        usage: B::STORAGE | B::COPY_DST,
    })
}

fn cache(bytes: u64) -> Cache<u32> {
    Cache::new(
        Limits::default(),
        Features::empty(),
        VIEW,
        Budget::shared(bytes),
    )
    .unwrap()
}

fn submit(pool: &mut Cache<u32>) -> Arc<AtomicBool> {
    let signal = Arc::new(AtomicBool::new(false));
    assert!(pool.seal(signal.clone()));
    signal
}

fn complete(pool: &mut Cache<u32>) {
    submit(pool).store(true, Ordering::Release);
    assert_eq!(pool.collect(), 1);
}

fn check(pool: &Cache<u32>) -> Snapshot {
    let s = pool.snapshot();
    assert_eq!(s.submissions - s.completed, s.pending_submissions as u64);
    assert!(s.resident_bytes() <= s.budget.total && s.resident_bytes() <= s.peak_bytes);
    assert!(s.textures.resident.bytes <= s.budget.textures);
    assert!(s.buffers.resident.bytes <= s.budget.buffers);
    for c in [s.textures, s.buffers] {
        assert_eq!(
            c.resident.bytes,
            c.idle.bytes + c.recording.bytes + c.in_flight.bytes
        );
        assert_eq!(
            c.resident.count,
            c.idle.count + c.recording.count + c.in_flight.count
        );
        assert_eq!(
            c.allocations,
            c.evictions + c.resize_drops + c.abandoned + c.resident.count as u64
        );
        assert!(c.retiring.bytes <= c.in_flight.bytes && c.resident.bytes <= c.peak_bytes);
    }
    s
}

#[test]
fn cairn_description_and_texture_footprints() {
    let bytes = |t: TextureDesc| t.estimated_bytes(&Limits::default(), Features::empty());
    let t = image();
    assert_eq!(bytes(t), Ok(128));
    assert_eq!(
        bytes(TextureDesc {
            format: F::Rgba16Float,
            layers: 2,
            mip_levels: 4,
            ..t
        }),
        Ok((32 + 8 + 2 + 1) * 2 * 8)
    );
    assert_eq!(
        bytes(TextureDesc {
            samples: 4,
            format: F::Depth32Float,
            ..t
        }),
        Ok(512)
    );
    assert_eq!(
        bytes(TextureDesc {
            format: F::Depth24PlusStencil8,
            ..t
        }),
        Ok(256)
    );
    let bc = TextureDesc {
        format: F::Bc1RgbaUnorm,
        usage: U::TEXTURE_BINDING,
        mip_levels: 4,
        ..t
    };
    assert_eq!(bytes(bc), Err(Error::UnsupportedFormat(bc.format)));
    let compressed =
        |t: TextureDesc| t.estimated_bytes(&Limits::default(), Features::TEXTURE_COMPRESSION_BC);
    assert_eq!(compressed(bc), Ok((2 + 1 + 1 + 1) * 8));
    assert_eq!(
        compressed(TextureDesc { width: 9, ..bc }),
        Err(Error::UnalignedBlocks)
    );
}

#[test]
fn validation_rejects_bad_shapes_and_usages_before_creation() {
    let mut pool = cache(1024);
    let t = image();
    let invalid = [
        TextureDesc { width: 0, ..t },
        TextureDesc { height: 0, ..t },
        TextureDesc { layers: 0, ..t },
        TextureDesc {
            layers: u32::MAX,
            ..t
        },
        TextureDesc { mip_levels: 0, ..t },
        TextureDesc { mip_levels: 5, ..t },
        TextureDesc { samples: 0, ..t },
        TextureDesc { samples: 3, ..t },
        TextureDesc {
            samples: 4,
            layers: 2,
            ..t
        },
        TextureDesc {
            samples: 4,
            mip_levels: 2,
            ..t
        },
        TextureDesc {
            samples: 4,
            usage: U::RENDER_ATTACHMENT | U::STORAGE_BINDING,
            ..t
        },
        TextureDesc {
            usage: U::empty(),
            ..t
        },
        TextureDesc {
            usage: U::TRANSIENT_ATTACHMENT | U::TEXTURE_BINDING,
            ..t
        },
        TextureDesc {
            format: F::Rgba8UnormSrgb,
            usage: U::STORAGE_BINDING,
            ..t
        },
        TextureDesc {
            format: F::NV12,
            ..t
        },
    ];
    for t in invalid {
        assert!(
            pool.acquire(Desc::Texture(t), Scope::Fixed, || panic!())
                .is_err()
        );
    }
    for d in [
        buffer(0),
        buffer(u64::MAX),
        Desc::Buffer(BufferDesc {
            size: 8,
            usage: B::empty(),
        }),
        Desc::Buffer(BufferDesc {
            size: 8,
            usage: B::MAP_READ | B::COPY_DST,
        }),
    ] {
        assert!(pool.acquire(d, Scope::Fixed, || panic!()).is_err());
    }
    let s = check(&pool);
    assert_eq!(s.textures.invalid_requests, invalid.len() as u64);
    assert_eq!(s.buffers.invalid_requests, 4);
    assert_eq!(s.resident_bytes(), 0);
}

#[test]
fn checked_arithmetic_and_buffer_alignment() {
    let limits = Limits {
        max_texture_dimension_2d: u32::MAX,
        max_buffer_size: u64::MAX,
        ..Default::default()
    };
    let huge = TextureDesc {
        width: u32::MAX,
        height: u32::MAX,
        ..image()
    };
    assert_eq!(
        huge.estimated_bytes(&limits, Features::empty()),
        Err(Error::SizeOverflow)
    );
    let bytes = |size, usage| BufferDesc { size, usage }.estimated_bytes(&limits);
    assert_eq!(bytes(5, B::COPY_DST), Ok(8));
    assert_eq!(bytes(8, B::VERTEX), Ok(12));
    assert_eq!(bytes(u64::MAX, B::VERTEX), Err(Error::SizeOverflow));
    assert_eq!(bytes(u64::MAX, B::COPY_DST), Err(Error::SizeOverflow));
    let budget = Budget::shared(u64::MAX);
    assert!(!budget.fits(u64::MAX, 1));
    assert!(budget.reserve(false, u64::MAX).unwrap().fits(0, 0));
}

#[test]
fn no_alias_within_recording_or_between_unfinished_submissions() {
    let mut pool = cache(384);
    let t = Desc::Texture(image());
    let a = pool.acquire(t, Scope::Viewport, || 1).unwrap();
    let b = pool.acquire(t, Scope::Viewport, || 2).unwrap();
    assert_ne!(pool.resource(a), pool.resource(b));
    let first = submit(&mut pool);
    let c = pool.acquire(t, Scope::Viewport, || 3).unwrap();
    assert_eq!(*pool.resource(c), 3);
    let second = submit(&mut pool);
    for _ in 0..100 {
        assert_eq!(pool.collect(), 0);
    }
    assert_eq!(
        pool.acquire(t, Scope::Viewport, || panic!()),
        Err(Error::BudgetExceeded {
            requested_bytes: 128
        })
    );
    assert_eq!(check(&pool).textures.in_flight.count, 3);
    second.store(true, Ordering::Release);
    assert_eq!(pool.collect(), 1);
    let d = pool.acquire(t, Scope::Viewport, || panic!()).unwrap();
    assert_eq!(*pool.resource(d), 3);
    first.store(true, Ordering::Release);
    assert_eq!(pool.collect(), 1);
    assert_eq!(pool.collect(), 0);
    let s = check(&pool);
    assert_eq!((s.textures.recording.count, s.textures.idle.count), (1, 2));
    assert_eq!(
        (
            s.textures.allocations,
            s.textures.reuses,
            s.textures.budget_rejections
        ),
        (3, 1, 1)
    );
}

#[test]
fn all_descriptor_fields_and_scope_participate_in_reuse() {
    let mut pool = cache(4096);
    let t = image();
    let keys = [
        Desc::Texture(t),
        Desc::Texture(TextureDesc { width: 4, ..t }),
        Desc::Texture(TextureDesc { height: 2, ..t }),
        Desc::Texture(TextureDesc { layers: 2, ..t }),
        Desc::Texture(TextureDesc { mip_levels: 2, ..t }),
        Desc::Texture(TextureDesc { samples: 4, ..t }),
        Desc::Texture(TextureDesc {
            format: F::Bgra8Unorm,
            ..t
        }),
        Desc::Texture(TextureDesc {
            usage: U::RENDER_ATTACHMENT,
            ..t
        }),
        buffer(13),
        buffer(16),
        Desc::Buffer(BufferDesc {
            size: 16,
            usage: B::UNIFORM,
        }),
    ];
    for (n, key) in keys.iter().enumerate() {
        let i = pool.acquire(*key, Scope::Fixed, || n as u32).unwrap();
        assert_eq!(*pool.resource(i), n as u32);
        complete(&mut pool);
    }
    pool.acquire(Desc::Texture(t), Scope::Viewport, || 71)
        .unwrap();
    pool.acquire(buffer(16), Scope::Viewport, || 72).unwrap();
    complete(&mut pool);
    for (n, key) in keys.iter().enumerate().rev() {
        let i = pool.acquire(*key, Scope::Fixed, || panic!()).unwrap();
        assert_eq!(*pool.resource(i), n as u32);
    }
    let s = check(&pool);
    assert_eq!((s.textures.allocations, s.buffers.allocations), (9, 4));
    assert_eq!((s.textures.reuses, s.buffers.reuses), (8, 3));
}

#[test]
fn global_limit_evicts_oldest_available_across_classes() {
    let mut pool = cache(192);
    pool.acquire(buffer(32), Scope::Fixed, || 1).unwrap();
    pool.acquire(Desc::Texture(image()), Scope::Viewport, || 2)
        .unwrap();
    complete(&mut pool);
    pool.acquire(buffer(64), Scope::Fixed, || 3).unwrap();
    let s = check(&pool);
    assert_eq!(s.resident_bytes(), 192);
    assert_eq!((s.buffers.evictions, s.textures.evictions), (1, 0));
    assert_eq!(pool.trim_idle(), 128);
    let s = check(&pool);
    assert_eq!(s.buffers.recording.bytes, 64);
    assert_eq!(s.peak_bytes, 192);
}

#[test]
fn class_pressure_precedes_global_eviction_and_pinned_memory_survives_shrink() {
    let mut pool = cache(256);
    pool.acquire(buffer(64), Scope::Fixed, || 1).unwrap();
    pool.acquire(Desc::Texture(image()), Scope::Fixed, || 2)
        .unwrap();
    complete(&mut pool);
    let budget = Budget {
        total: 192,
        textures: 128,
        buffers: 64,
    };
    pool.set_budget(budget).unwrap();
    pool.acquire(Desc::Texture(image()), Scope::Viewport, || 3)
        .unwrap();
    let fence = submit(&mut pool);
    assert_eq!(
        pool.set_budget(Budget::shared(127)),
        Err(Error::BudgetInUse)
    );
    let s = check(&pool);
    assert_eq!(s.budget, budget);
    assert_eq!((s.textures.evictions, s.buffers.evictions), (1, 0));
    assert_eq!(
        pool.acquire(buffer(65), Scope::Fixed, || panic!()),
        Err(Error::BudgetExceeded {
            requested_bytes: 68
        })
    );
    assert_eq!(check(&pool).buffers.idle.bytes, 64);
    assert_eq!(pool.trim_idle(), 64);
    assert_eq!(check(&pool).textures.in_flight.bytes, 128);
    fence.store(true, Ordering::Release);
    pool.collect();
    pool.set_budget(Budget::shared(0)).unwrap();
    assert_eq!(check(&pool).resident_bytes(), 0);
}

#[test]
fn impossible_request_leaves_even_unrelated_idle_resources_intact() {
    let mut pool = cache(160);
    pool.acquire(buffer(32), Scope::Fixed, || 1).unwrap();
    complete(&mut pool);
    pool.acquire(Desc::Texture(image()), Scope::Viewport, || 2)
        .unwrap();
    assert_eq!(
        pool.acquire(buffer(64), Scope::Fixed, || panic!()),
        Err(Error::BudgetExceeded {
            requested_bytes: 64
        })
    );
    let i = pool.acquire(buffer(32), Scope::Fixed, || panic!()).unwrap();
    assert_eq!(*pool.resource(i), 1);
    assert_eq!(check(&pool).buffers.evictions, 0);
}

#[test]
fn invalid_and_identical_resizes_preserve_existing_state() {
    let mut pool = cache(256);
    pool.acquire(Desc::Texture(image()), Scope::Viewport, || 1)
        .unwrap();
    complete(&mut pool);
    for v in [
        Viewport { width: 0, ..VIEW },
        Viewport { height: 0, ..VIEW },
        Viewport {
            width: u32::MAX,
            ..VIEW
        },
    ] {
        assert_eq!(pool.resize(v), Err(Error::InvalidExtent(v)));
    }
    assert_eq!(pool.resize(VIEW), Ok(false));
    let s = check(&pool);
    assert_eq!(
        (
            s.viewport,
            s.resizes,
            s.invalid_resizes,
            s.textures.idle.count
        ),
        (VIEW, 0, 3, 1)
    );
    assert_eq!(pool.resize(NEXT), Ok(true));
    assert_eq!(
        pool.acquire(Desc::Texture(image()), Scope::Viewport, || panic!()),
        Err(Error::ViewportMismatch {
            expected: NEXT,
            requested: VIEW
        })
    );
    let s = check(&pool);
    assert_eq!((s.resident_bytes(), s.textures.resize_drops), (0, 1));
}

#[test]
fn resize_round_trip_retires_old_batches_only_after_their_callback() {
    let mut pool = cache(160);
    let tex = Desc::Texture(image());
    pool.acquire(tex, Scope::Viewport, || 1).unwrap();
    pool.acquire(buffer(16), Scope::Viewport, || 2).unwrap();
    pool.acquire(buffer(16), Scope::Fixed, || 3).unwrap();
    let fence = submit(&mut pool);
    pool.resize(NEXT).unwrap();
    pool.resize(VIEW).unwrap();
    let s = check(&pool);
    assert_eq!(
        (s.textures.retiring.bytes, s.buffers.retiring.bytes),
        (128, 16)
    );
    assert_eq!(s.resident_bytes(), 160);
    assert!(pool.acquire(tex, Scope::Viewport, || panic!()).is_err());
    assert_eq!(pool.trim_idle(), 0);
    fence.store(true, Ordering::Release);
    pool.collect();
    let s = check(&pool);
    assert_eq!(
        (
            s.resident_bytes(),
            s.textures.resize_drops,
            s.buffers.resize_drops
        ),
        (16, 1, 1)
    );
    let i = pool.acquire(buffer(16), Scope::Fixed, || panic!()).unwrap();
    assert_eq!(*pool.resource(i), 3);
    let i = pool.acquire(tex, Scope::Viewport, || 4).unwrap();
    assert_eq!(*pool.resource(i), 4);
}

#[test]
fn abandoned_frames_are_not_reissued_or_counted_as_submissions() {
    let mut pool = cache(128);
    pool.acquire(buffer(128), Scope::Fixed, || 1).unwrap();
    pool.abandon();
    pool.abandon();
    assert!(!pool.seal(Arc::new(AtomicBool::new(false))));
    let s = check(&pool);
    assert_eq!(
        (
            s.resident_bytes(),
            s.buffers.abandoned,
            s.abandoned_frames,
            s.submissions
        ),
        (0, 1, 1, 0)
    );
    let i = pool.acquire(buffer(128), Scope::Fixed, || 2).unwrap();
    assert_eq!(*pool.resource(i), 2);
}

#[test]
fn stable_workload_plateaus_after_warmup() {
    let mut pool = cache(144);
    for _ in 0..512 {
        pool.acquire(Desc::Texture(image()), Scope::Viewport, || 1)
            .unwrap();
        pool.acquire(buffer(16), Scope::Fixed, || 2).unwrap();
        complete(&mut pool);
        check(&pool);
    }
    let s = pool.snapshot();
    assert_eq!((s.textures.allocations, s.buffers.allocations), (1, 1));
    assert_eq!((s.textures.reuses, s.buffers.reuses), (511, 511));
    assert_eq!((s.completed, s.peak_bytes), (512, 144));
}

#[test]
fn late_callback_from_a_retired_viewport_cannot_displace_its_replacement() {
    let mut pool = cache(320);
    let tex = Desc::Texture(image());
    pool.acquire(tex, Scope::Viewport, || 1).unwrap();
    pool.acquire(buffer(32), Scope::Viewport, || 2).unwrap();
    let old = submit(&mut pool);
    pool.resize(NEXT).unwrap();
    pool.resize(VIEW).unwrap();
    pool.acquire(tex, Scope::Viewport, || 3).unwrap();
    pool.acquire(buffer(32), Scope::Viewport, || 4).unwrap();
    let current = submit(&mut pool);
    let s = check(&pool);
    assert_eq!(
        (s.textures.in_flight.count, s.textures.retiring.count),
        (2, 1)
    );
    assert_eq!(
        (s.buffers.in_flight.count, s.buffers.retiring.count),
        (2, 1)
    );
    current.store(true, Ordering::Release);
    assert_eq!(pool.collect(), 1);
    assert_eq!(check(&pool).textures.idle.count, 1);
    old.store(true, Ordering::Release);
    assert_eq!(pool.collect(), 1);
    let a = pool.acquire(tex, Scope::Viewport, || panic!()).unwrap();
    let b = pool
        .acquire(buffer(32), Scope::Viewport, || panic!())
        .unwrap();
    assert_eq!((*pool.resource(a), *pool.resource(b)), (3, 4));
    let s = check(&pool);
    assert_eq!((s.resident_bytes(), s.peak_bytes), (160, 320));
    assert_eq!((s.textures.resize_drops, s.buffers.resize_drops), (1, 1));
}
